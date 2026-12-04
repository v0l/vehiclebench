use std::sync::{Arc, Mutex};
use std::time::Duration;

use canif::{
    BitTimingConst, DeviceConfig, FEATURE_BT_CONST_EXT, FEATURE_FD, FEATURE_LISTEN_ONLY,
    FEATURE_LOOP_BACK, Frame, GsIo, HostFrame, MODE_START, REQ_BITTIMING, REQ_BT_CONST,
    REQ_BT_CONST_EXT, REQ_DATA_BITTIMING, REQ_DEVICE_CONFIG, REQ_HOST_FORMAT, REQ_MODE, RX_ECHO_ID,
    encode_bt_const, encode_device_config, encode_host_frame, frame_size, parse_bit_timing,
    parse_host_frame, parse_mode,
};
use isotp::{CanBus, CanFrame};

#[derive(Clone, Debug, Default)]
pub struct GsStats {
    pub transmitted: Vec<CanFrame>,
    pub mode_flags: Option<u32>,
    pub started: bool,
    pub bit_timing: Option<canif::BitTiming>,
    pub data_bit_timing: Option<canif::BitTiming>,
    pub host_format: bool,
}

pub const CANABLE_G431: BitTimingConst = BitTimingConst {
    features: FEATURE_LISTEN_ONLY | FEATURE_LOOP_BACK | FEATURE_FD | FEATURE_BT_CONST_EXT,
    clock: 170_000_000,
    tseg1_min: 1,
    tseg1_max: 256,
    tseg2_min: 1,
    tseg2_max: 128,
    sjw_max: 128,
    brp_min: 1,
    brp_max: 512,
    brp_inc: 1,
};

pub const CANDLELIGHT_F042: BitTimingConst = BitTimingConst {
    features: FEATURE_LISTEN_ONLY | FEATURE_LOOP_BACK,
    clock: 48_000_000,
    tseg1_min: 1,
    tseg1_max: 16,
    tseg2_min: 1,
    tseg2_max: 8,
    sjw_max: 4,
    brp_min: 1,
    brp_max: 1024,
    brp_inc: 1,
};

pub struct GsDevice<B: CanBus> {
    bus: B,
    constants: BitTimingConst,
    stats: Arc<Mutex<GsStats>>,
    fd: bool,
    listen_only: bool,
    loopback: bool,
    pending_echo: Vec<Vec<u8>>,
}

pub struct GsHandle {
    stats: Arc<Mutex<GsStats>>,
}

impl GsHandle {
    pub fn stats(&self) -> GsStats {
        self.stats.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl<B: CanBus> GsDevice<B> {
    pub fn new(bus: B, constants: BitTimingConst) -> (Self, GsHandle) {
        let stats = Arc::new(Mutex::new(GsStats::default()));
        (
            GsDevice {
                bus,
                constants,
                stats: stats.clone(),
                fd: false,
                listen_only: false,
                loopback: false,
                pending_echo: Vec::new(),
            },
            GsHandle { stats },
        )
    }

    fn stats(&self) -> std::sync::MutexGuard<'_, GsStats> {
        self.stats.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<B: CanBus> GsIo for GsDevice<B> {
    fn control_out(&mut self, request: u8, _value: u16, data: &[u8]) -> Result<(), String> {
        match request {
            REQ_HOST_FORMAT => {
                self.stats().host_format = data == 0xBEEFu32.to_le_bytes();
                Ok(())
            }
            REQ_BITTIMING => {
                self.stats().bit_timing = Some(parse_bit_timing(data)?);
                Ok(())
            }
            REQ_DATA_BITTIMING => {
                self.stats().data_bit_timing = Some(parse_bit_timing(data)?);
                Ok(())
            }
            REQ_MODE => {
                let (mode, flags) = parse_mode(data)?;
                if mode == MODE_START {
                    if flags & !self.constants.features != 0 {
                        return Err("the device refused a mode it does not offer".into());
                    }
                    self.fd = flags & FEATURE_FD != 0;
                    self.listen_only = flags & FEATURE_LISTEN_ONLY != 0;
                    self.loopback = flags & FEATURE_LOOP_BACK != 0;
                    let mut s = self.stats();
                    s.mode_flags = Some(flags);
                    s.started = true;
                } else {
                    self.stats().started = false;
                }
                Ok(())
            }
            other => Err(format!("unknown request {other}")),
        }
    }

    fn control_in(&mut self, request: u8, _value: u16, len: usize) -> Result<Vec<u8>, String> {
        let mut out = match request {
            REQ_DEVICE_CONFIG => encode_device_config(&DeviceConfig {
                channels: 1,
                sw_version: 2,
                hw_version: 1,
            }),
            REQ_BT_CONST => encode_bt_const(&self.constants),
            REQ_BT_CONST_EXT => {
                let mut v = encode_bt_const(&self.constants);
                v.extend_from_slice(&encode_bt_const(&self.constants)[8..]);
                v
            }
            other => return Err(format!("unknown request {other}")),
        };
        out.truncate(len);
        Ok(out)
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<(), String> {
        let hf = parse_host_frame(data, self.fd, false).ok_or("short frame")?;
        let echo = HostFrame {
            echo_id: hf.echo_id,
            ..hf.clone()
        };
        if self.listen_only {
            return Err("a listen only device must not transmit".into());
        }
        let frame = CanFrame::new(hf.frame.id, &hf.frame.data);
        self.stats().transmitted.push(frame.clone());
        if !self.loopback {
            self.bus.send(&frame).map_err(|e| e.to_string())?;
        } else {
            self.pending_echo.push(encode_host_frame(
                RX_ECHO_ID,
                &Frame::classic(frame.id, &frame.data),
                self.fd,
                false,
            ));
        }
        self.pending_echo
            .push(encode_host_frame(echo.echo_id, &echo.frame, self.fd, false));
        Ok(())
    }

    fn bulk_in(&mut self, max: usize, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let size = frame_size(self.fd, false);
        let mut out: Vec<u8> = Vec::new();
        while !self.pending_echo.is_empty() && out.len() + size <= max {
            out.extend_from_slice(&self.pending_echo.remove(0));
        }
        let mut wait = if out.is_empty() {
            timeout
        } else {
            Duration::ZERO
        };
        while out.len() + size <= max {
            match self.bus.recv(wait).map_err(|e| e.to_string())? {
                Some(f) => {
                    out.extend_from_slice(&encode_host_frame(
                        RX_ECHO_ID,
                        &Frame::classic(f.id, &f.data),
                        self.fd,
                        false,
                    ));
                    wait = Duration::ZERO;
                }
                None => break,
            }
        }
        Ok((!out.is_empty()).then_some(out))
    }

    fn describe(&self) -> String {
        "simulated device 1d50:606f".into()
    }
}

pub struct Recording<I: GsIo> {
    inner: I,
    lines: Arc<Mutex<Vec<String>>>,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl<I: GsIo> Recording<I> {
    pub fn new(inner: I) -> (Self, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        (
            Recording {
                inner,
                lines: lines.clone(),
            },
            lines,
        )
    }

    fn note(&self, line: String) {
        self.lines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(line);
    }
}

impl<I: GsIo> GsIo for Recording<I> {
    fn control_out(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), String> {
        self.note(format!("ctrl-out {request:02x} {value:04x} {}", hex(data)));
        self.inner.control_out(request, value, data)
    }

    fn control_in(&mut self, request: u8, value: u16, len: usize) -> Result<Vec<u8>, String> {
        let got = self.inner.control_in(request, value, len)?;
        self.note(format!("ctrl-in {request:02x} {value:04x} {}", hex(&got)));
        Ok(got)
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<(), String> {
        self.note(format!("bulk-out {}", hex(data)));
        self.inner.bulk_out(data)
    }

    fn bulk_in(&mut self, max: usize, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let got = self.inner.bulk_in(max, timeout)?;
        if let Some(g) = &got {
            self.note(format!("bulk-in {}", hex(g)));
        }
        Ok(got)
    }

    fn describe(&self) -> String {
        self.inner.describe()
    }

    fn close(&mut self) {
        self.inner.close()
    }
}

pub struct Replay {
    steps: Vec<(String, Vec<u8>)>,
    at: usize,
    pub mismatches: Vec<String>,
}

impl Replay {
    pub fn from_text(text: &str) -> Self {
        let steps = text
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .map(|l| {
                let (kind_and_head, payload) = match l.rsplit_once(' ') {
                    Some((head, payload)) if !payload.is_empty() => (head, payload),
                    _ => (l, ""),
                };
                let bytes = (0..payload.len() / 2)
                    .filter_map(|i| u8::from_str_radix(&payload[i * 2..i * 2 + 2], 16).ok())
                    .collect();
                (kind_and_head.to_string(), bytes)
            })
            .collect();
        Replay {
            steps,
            at: 0,
            mismatches: Vec::new(),
        }
    }

    fn expect(&mut self, head: String, payload: &[u8]) -> Option<Vec<u8>> {
        let Some((want, bytes)) = self.steps.get(self.at).cloned() else {
            self.mismatches.push(format!("unexpected {head}"));
            return None;
        };
        self.at += 1;
        if want.starts_with("ctrl-in") || want.starts_with("bulk-in") {
            if want != head {
                self.mismatches.push(format!("wanted {want}, got {head}"));
            }
            return Some(bytes);
        }
        if want != head || bytes != payload {
            self.mismatches.push(format!(
                "wanted {want} {}, got {head} {}",
                hex(&bytes),
                hex(payload)
            ));
        }
        Some(Vec::new())
    }

    pub fn finished(&self) -> bool {
        self.at >= self.steps.len()
    }
}

impl GsIo for &mut Replay {
    fn control_out(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), String> {
        (**self).control_out(request, value, data)
    }

    fn control_in(&mut self, request: u8, value: u16, len: usize) -> Result<Vec<u8>, String> {
        (**self).control_in(request, value, len)
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<(), String> {
        (**self).bulk_out(data)
    }

    fn bulk_in(&mut self, max: usize, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        (**self).bulk_in(max, timeout)
    }

    fn describe(&self) -> String {
        (**self).describe()
    }
}

impl GsIo for Replay {
    fn control_out(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), String> {
        self.expect(format!("ctrl-out {request:02x} {value:04x}"), data)
            .map(|_| ())
            .ok_or_else(|| "replay ended".into())
    }

    fn control_in(&mut self, request: u8, value: u16, _len: usize) -> Result<Vec<u8>, String> {
        self.expect(format!("ctrl-in {request:02x} {value:04x}"), &[])
            .ok_or_else(|| "replay ended".into())
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<(), String> {
        self.expect("bulk-out".into(), data)
            .map(|_| ())
            .ok_or_else(|| "replay ended".into())
    }

    fn bulk_in(&mut self, _max: usize, _timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        match self.steps.get(self.at) {
            Some((want, _)) if want == "bulk-in" => Ok(self.expect("bulk-in".into(), &[])),
            _ => Ok(None),
        }
    }

    fn describe(&self) -> String {
        "recorded transfers".into()
    }
}
