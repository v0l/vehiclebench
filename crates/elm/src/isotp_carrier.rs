use std::collections::{BTreeMap, VecDeque};
use std::thread;
use std::time::Duration;

use isotp::{
    CanId, Fed, FlowStatus, IsoTpConfig, Reassembler, Received, SINGLE_MAX, Transport,
    TransportError, segment,
};
use link::Link;

use crate::frames::HeaderFormat;
use crate::reply::{Fault, Reply};
use crate::session::{Elm, ElmError};

pub struct SetupError<L: Link> {
    pub elm: Elm<L>,
    pub error: TransportError,
}

pub struct ElmTransport<L: Link> {
    elm: Elm<L>,
    config: IsoTpConfig,
    format: HeaderFormat,
    queue: VecDeque<Received>,
    reassembly: BTreeMap<CanId, Reassembler>,
    functional_header_set: bool,
    last_was_pending: bool,
}

fn adapter_err(e: ElmError) -> TransportError {
    TransportError::Adapter(e.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn header_commands(id: CanId) -> Vec<String> {
    if id.is_extended() {
        let raw = id.raw();
        vec![
            format!("ATCP{:02X}", (raw >> 24) & 0x1F),
            format!("ATSH{:06X}", raw & 0xFF_FFFF),
        ]
    } else {
        vec![format!("ATSH{:03X}", id.raw())]
    }
}

impl<L: Link> ElmTransport<L> {
    pub fn new(mut elm: Elm<L>, config: IsoTpConfig) -> Result<Self, Box<SetupError<L>>> {
        let format = elm.header_format();
        let wanted = if config.tx_id.is_extended() {
            HeaderFormat::Can29
        } else {
            HeaderFormat::Can11
        };
        if format != wanted {
            let have = elm
                .protocol()
                .map(|p| p.to_string())
                .unwrap_or_else(|| "no protocol".into());
            let err = TransportError::Unsupported(format!(
                "the adapter is on {have}, which does not carry {} bit CAN ids such as {}",
                if wanted == HeaderFormat::Can29 {
                    29
                } else {
                    11
                },
                config.tx_id
            ));
            return Err(Box::new(SetupError { elm, error: err }));
        }
        let mut setup = vec!["ATH1".to_string(), "ATCAF0".to_string()];
        setup.extend(header_commands(config.tx_id));
        setup.push(format!("ATCRA{}", config.rx_id.hex()));
        setup.push(format!("ATFCSH{}", config.tx_id.hex()));
        setup.push(format!(
            "ATFCSD30{:02X}{:02X}",
            config.block_size, config.st_min
        ));
        setup.push("ATFCSM1".into());
        for cmd in &setup {
            if let Err(e) = expect_ok(&mut elm, cmd) {
                return Err(Box::new(SetupError {
                    elm,
                    error: adapter_err(e),
                }));
            }
        }
        Ok(ElmTransport {
            elm,
            config,
            format,
            queue: VecDeque::new(),
            reassembly: BTreeMap::new(),
            functional_header_set: false,
            last_was_pending: false,
        })
    }

    pub fn elm(&self) -> &Elm<L> {
        &self.elm
    }

    pub fn elm_mut(&mut self) -> &mut Elm<L> {
        &mut self.elm
    }

    pub fn into_elm(self) -> Elm<L> {
        self.elm
    }

    pub fn into_obd_elm(mut self) -> Result<Elm<L>, Box<SetupError<L>>> {
        let functional = match self.config.functional_id {
            Some(id) => header_commands(id),
            None if self.format == HeaderFormat::Can29 => {
                vec!["ATCP18".into(), "ATSHDB33F1".into()]
            }
            None => vec!["ATSH7DF".into()],
        };
        let mut cmds = vec![
            "ATR1".to_string(),
            "ATCAF1".into(),
            "ATFCSM0".into(),
            "ATCRA".into(),
        ];
        cmds.extend(functional);
        for cmd in cmds {
            if let Err(e) = expect_ok(&mut self.elm, &cmd) {
                return Err(Box::new(SetupError {
                    elm: self.elm,
                    error: adapter_err(e),
                }));
            }
        }
        Ok(self.elm)
    }

    pub fn config(&self) -> &IsoTpConfig {
        &self.config
    }

    fn header_digits(&self) -> usize {
        if self.format == HeaderFormat::Can29 {
            8
        } else {
            3
        }
    }

    fn split_line(&self, line: &str) -> Result<(CanId, Vec<u8>), TransportError> {
        let c: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        let digits = self.header_digits();
        let bad = || TransportError::Adapter(format!("could not read the CAN line {line:?}"));
        if !c.is_ascii() || c.len() < digits + 2 || !(c.len() - digits).is_multiple_of(2) {
            return Err(bad());
        }
        let raw = u32::from_str_radix(&c[..digits], 16).map_err(|_| bad())?;
        let id = if digits == 8 {
            CanId::extended(raw)
        } else {
            CanId::standard(raw)
        };
        let data = (digits..c.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&c[i..i + 2], 16).map_err(|_| bad()))
            .collect::<Result<Vec<u8>, _>>()?;
        Ok((id, data))
    }

    fn run(&mut self, command: &str) -> Result<Reply, TransportError> {
        match self.elm.command(command) {
            Ok(reply) => match &reply.fault {
                None | Some(Fault::NoData) => Ok(reply),
                Some(f) => Err(TransportError::Adapter(format!("{command}: {f}"))),
            },
            Err(ElmError::Timeout { .. }) => Ok(Reply {
                fault: Some(Fault::NoData),
                ..Reply::default()
            }),
            Err(e) => Err(adapter_err(e)),
        }
    }

    fn absorb(&mut self, reply: &Reply) -> Result<Vec<isotp::FlowControl>, TransportError> {
        let mut flows = Vec::new();
        for line in &reply.lines {
            let (id, data) = self.split_line(line)?;
            let r = self
                .reassembly
                .entry(id)
                .or_insert_with(|| Reassembler::new(0));
            match r.feed(id, &data)? {
                Fed::Message(payload) => self.queue.push_back(Received { from: id, payload }),
                Fed::Flow(fc) => flows.push(fc),
                Fed::SendFlowControl | Fed::More | Fed::Ignored(_) => {}
            }
        }
        Ok(flows)
    }

    fn restore_headers(&mut self) -> Result<(), TransportError> {
        if !self.functional_header_set {
            return Ok(());
        }
        self.functional_header_set = false;
        let mut cmds = header_commands(self.config.tx_id);
        cmds.push(format!("ATCRA{}", self.config.rx_id.hex()));
        for cmd in cmds {
            expect_ok(&mut self.elm, &cmd).map_err(adapter_err)?;
        }
        Ok(())
    }

    fn set_responses(&mut self, on: bool) -> Result<(), TransportError> {
        expect_ok(&mut self.elm, if on { "ATR1" } else { "ATR0" }).map_err(adapter_err)
    }

    fn wait_flow(&mut self, reply: &Reply) -> Result<isotp::FlowControl, TransportError> {
        let flows = self.absorb(reply)?;
        let Some(fc) = flows.into_iter().last() else {
            return Err(TransportError::FlowControlTimeout {
                id: self.config.rx_id,
                waited: self.elm.timeouts().command,
            });
        };
        match fc.status {
            FlowStatus::ContinueToSend => Ok(fc),
            FlowStatus::Overflow => Err(TransportError::Overflow {
                id: self.config.rx_id,
            }),
            FlowStatus::Wait => Err(TransportError::Unsupported(format!(
                "{} sent a flow control wait, which an ELM327 cannot wait on",
                self.config.rx_id
            ))),
        }
    }

    fn send_multi(&mut self, frames: Vec<Vec<u8>>) -> Result<(), TransportError> {
        let mut iter = frames.into_iter();
        let first = iter.next().expect("segment gives at least one frame");
        let reply = self.run(&hex(&first))?;
        let mut fc = self.wait_flow(&reply)?;
        let mut rest: Vec<Vec<u8>> = iter.collect();
        while !rest.is_empty() {
            let take = if fc.block_size == 0 {
                rest.len()
            } else {
                usize::from(fc.block_size).min(rest.len())
            };
            let block: Vec<Vec<u8>> = rest.drain(..take).collect();
            let last_of_all = rest.is_empty();
            let gap = fc.separation();
            if block.len() > 1 {
                self.set_responses(false)?;
                for f in &block[..block.len() - 1] {
                    self.run(&hex(f))?;
                    if !gap.is_zero() {
                        thread::sleep(gap);
                    }
                }
                self.set_responses(true)?;
            }
            let reply = self.run(&hex(block.last().expect("non empty block")))?;
            if last_of_all {
                self.absorb(&reply)?;
            } else {
                fc = self.wait_flow(&reply)?;
            }
        }
        Ok(())
    }
}

fn expect_ok<L: Link>(elm: &mut Elm<L>, cmd: &str) -> Result<(), ElmError> {
    let reply = elm.command(cmd)?;
    if reply.is_ok() {
        Ok(())
    } else {
        Err(ElmError::Adapter {
            command: cmd.to_string(),
            fault: reply.fault.unwrap_or(Fault::NotUnderstood),
        })
    }
}

impl<L: Link> Transport for ElmTransport<L> {
    fn send(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        self.last_was_pending = false;
        self.queue.clear();
        self.restore_headers()?;
        let frames = segment(payload, None)?;
        if payload.len() <= SINGLE_MAX {
            let reply = self.run(&hex(&frames[0]))?;
            self.absorb(&reply)?;
            return Ok(());
        }
        self.send_multi(frames)
    }

    fn send_functional(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        let Some(id) = self.config.functional_id else {
            return Err(TransportError::Unsupported(
                "this channel has no functional address".into(),
            ));
        };
        if payload.len() > SINGLE_MAX {
            return Err(TransportError::FunctionalTooLong {
                length: payload.len(),
            });
        }
        if !self.functional_header_set {
            let mut cmds = header_commands(id);
            cmds.push("ATCRA".into());
            for cmd in cmds {
                expect_ok(&mut self.elm, &cmd).map_err(adapter_err)?;
            }
            self.functional_header_set = true;
        }
        let frames = segment(payload, None)?;
        let reply = self.run(&hex(&frames[0]))?;
        self.absorb(&reply)?;
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Received>, TransportError> {
        if let Some(r) = self.queue.pop_front() {
            let p = &r.payload;
            self.last_was_pending = p.len() >= 3 && p[0] == 0x7F && p[2] == 0x78;
            return Ok(Some(r));
        }
        if std::mem::take(&mut self.last_was_pending) {
            return Err(TransportError::Adapter(format!(
                "{} answered response pending (NRC 78) and the adapter stopped listening before the answer came; an ELM327 hears only what arrives before its prompt",
                self.config.rx_id
            )));
        }
        if let Some((id, (got, length, _))) = self
            .reassembly
            .iter()
            .find_map(|(id, r)| r.in_progress().map(|p| (*id, p)))
        {
            self.reassembly.remove(&id);
            return Err(TransportError::ConsecutiveTimeout {
                id,
                got,
                length,
                waited: self.elm.timeouts().command,
            });
        }
        let _ = timeout;
        Ok(None)
    }

    fn target(&self) -> CanId {
        self.config.tx_id
    }

    fn describe(&self) -> String {
        format!(
            "ISO-TP {} to {} through the ELM327 on {}",
            self.config.tx_id,
            self.config.rx_id,
            self.elm.link().describe()
        )
    }
}
