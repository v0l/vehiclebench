use link::Link;
use obd::{
    Dtc, PID_CALIBRATION_ID, PID_CVN, Reading, SERVICE_CURRENT_DATA, SERVICE_PENDING_DTCS,
    SERVICE_PERMANENT_DTCS, SERVICE_STORED_DTCS, SERVICE_VEHICLE_INFO, SUPPORT_PIDS,
    decode_calibration_ids, decode_cvns, decode_dtcs, decode_pid, decode_vin, pid_data,
    supported_from_bitmap,
};

use crate::frames::{EcuId, Message};
use crate::identify::{Check, CheckResult};
use crate::reply::Fault;
use crate::session::{Elm, ElmError, OBD_WRITE_SERVICES};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EcuDtcs {
    pub ecu: EcuId,
    pub codes: Vec<Dtc>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DtcReport {
    pub stored: Vec<EcuDtcs>,
    pub pending: Vec<EcuDtcs>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EcuInfo {
    pub ecu: EcuId,
    pub values: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundModule {
    pub ecu: EcuId,
    pub obd: bool,
    pub uds: bool,
}

impl FoundModule {
    pub fn speaks(&self) -> &'static str {
        match (self.obd, self.uds) {
            (true, true) => "OBD-II and UDS",
            (true, false) => "OBD-II",
            (false, true) => "UDS",
            (false, false) => "nothing",
        }
    }
}

type Grouped = Vec<(EcuId, Vec<Vec<u8>>)>;

fn group(messages: Vec<Message>) -> Grouped {
    let mut out: Vec<(EcuId, Vec<Vec<u8>>)> = Vec::new();
    for m in messages {
        match out.iter_mut().find(|(e, _)| *e == m.ecu) {
            Some((_, list)) => list.push(m.payload),
            None => out.push((m.ecu, vec![m.payload])),
        }
    }
    out
}

fn decode_err(command: &str, source: obd::DecodeError) -> ElmError {
    ElmError::Decode {
        command: command.to_string(),
        source,
    }
}

pub fn hex_command(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

pub fn parse_volts(text: &str) -> Option<f32> {
    let t = text.trim();
    let t = t.strip_suffix(['V', 'v']).unwrap_or(t).trim();
    let v: f32 = t.parse().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v)
}

pub trait ObdReads {
    fn obd_request_write(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError>;
    fn obd_is_can(&self) -> bool;
    fn battery_volts(&mut self) -> Result<f32, ElmError>;
    fn obd_describe(&self) -> String;

    fn obd_request(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError> {
        if let Some(&sid) = bytes.first()
            && OBD_WRITE_SERVICES.contains(&sid)
        {
            return Err(ElmError::Usage(format!(
                "mode {sid:02X} is a write to the car; writes go only through the write gate, which needs a confirmation for one control unit"
            )));
        }
        self.obd_request_write(bytes)
    }

    fn request_or_empty(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError> {
        match self.obd_request(bytes) {
            Err(ElmError::Adapter {
                fault: Fault::NoData,
                ..
            }) => Ok(Vec::new()),
            other => other,
        }
    }

    fn supported_pids(&mut self) -> Result<Vec<u8>, ElmError> {
        let mut supported = Vec::new();
        for base in SUPPORT_PIDS {
            if base != 0 && !supported.contains(&base) {
                break;
            }
            let req = [SERVICE_CURRENT_DATA, base];
            let messages = self.request_or_empty(&req)?;
            if messages.is_empty() && base == 0 {
                return Err(ElmError::Adapter {
                    command: hex_command(&req),
                    fault: Fault::NoData,
                });
            }
            for m in messages {
                let data = pid_data(SERVICE_CURRENT_DATA, base, &m.payload)
                    .map_err(|e| decode_err(&hex_command(&req), e))?;
                for pid in supported_from_bitmap(base, data) {
                    if !supported.contains(&pid) {
                        supported.push(pid);
                    }
                }
            }
        }
        supported.sort_unstable();
        Ok(supported)
    }

    fn find_modules(&mut self) -> Result<Vec<FoundModule>, ElmError> {
        let mut found: Vec<FoundModule> = Vec::new();
        for m in self.request_or_empty(&[SERVICE_CURRENT_DATA, 0x00])? {
            if m.payload.first() == Some(&0x41) && !found.iter().any(|f| f.ecu == m.ecu) {
                found.push(FoundModule {
                    ecu: m.ecu,
                    obd: true,
                    uds: false,
                });
            }
        }
        if self.obd_is_can() {
            for m in self.request_or_empty(&[0x3E, 0x00])? {
                if m.payload.first() != Some(&0x7E) {
                    continue;
                }
                match found.iter_mut().find(|f| f.ecu == m.ecu) {
                    Some(f) => f.uds = true,
                    None => found.push(FoundModule {
                        ecu: m.ecu,
                        obd: false,
                        uds: true,
                    }),
                }
            }
        }
        found.sort_by_key(|f| f.ecu);
        Ok(found)
    }

    fn read_pid(&mut self, pid: u8) -> Result<Reading, ElmError> {
        let req = [SERVICE_CURRENT_DATA, pid];
        let messages = self.obd_request(&req)?;
        let first = messages
            .into_iter()
            .next()
            .ok_or_else(|| ElmError::Adapter {
                command: hex_command(&req),
                fault: Fault::NoData,
            })?;
        decode_pid(pid, &first.payload).map_err(|e| decode_err(&hex_command(&req), e))
    }

    fn dtcs_of(&mut self, service: u8) -> Result<Vec<EcuDtcs>, ElmError> {
        let with_count = self.obd_is_can();
        let messages = self.request_or_empty(&[service])?;
        group(messages)
            .into_iter()
            .map(|(ecu, payloads)| {
                let codes = decode_dtcs(service, &payloads, with_count)
                    .map_err(|e| decode_err(&hex_command(&[service]), e))?;
                Ok(EcuDtcs { ecu, codes })
            })
            .collect()
    }

    fn read_dtcs(&mut self) -> Result<DtcReport, ElmError> {
        Ok(DtcReport {
            stored: self.dtcs_of(SERVICE_STORED_DTCS)?,
            pending: self.dtcs_of(SERVICE_PENDING_DTCS)?,
        })
    }

    fn read_permanent_dtcs(&mut self) -> Result<Vec<EcuDtcs>, ElmError> {
        self.dtcs_of(SERVICE_PERMANENT_DTCS)
    }

    fn read_calibration_ids(&mut self) -> Result<Vec<EcuInfo>, ElmError> {
        let with_count = self.obd_is_can();
        let command = hex_command(&[SERVICE_VEHICLE_INFO, PID_CALIBRATION_ID]);
        group(self.request_or_empty(&[SERVICE_VEHICLE_INFO, PID_CALIBRATION_ID])?)
            .into_iter()
            .map(|(ecu, payloads)| {
                let values = decode_calibration_ids(&payloads, with_count)
                    .map_err(|e| decode_err(&command, e))?;
                Ok(EcuInfo { ecu, values })
            })
            .collect()
    }

    fn read_cvns(&mut self) -> Result<Vec<EcuInfo>, ElmError> {
        let with_count = self.obd_is_can();
        let command = hex_command(&[SERVICE_VEHICLE_INFO, PID_CVN]);
        group(self.request_or_empty(&[SERVICE_VEHICLE_INFO, PID_CVN])?)
            .into_iter()
            .map(|(ecu, payloads)| {
                let values =
                    decode_cvns(&payloads, with_count).map_err(|e| decode_err(&command, e))?;
                Ok(EcuInfo { ecu, values })
            })
            .collect()
    }

    fn read_vin(&mut self) -> Result<String, ElmError> {
        let req = [SERVICE_VEHICLE_INFO, 0x02];
        let messages = self.obd_request(&req)?;
        let (_, payloads) =
            group(messages)
                .into_iter()
                .next()
                .ok_or_else(|| ElmError::Adapter {
                    command: hex_command(&req),
                    fault: Fault::NoData,
                })?;
        decode_vin(&payloads).map_err(|e| decode_err(&hex_command(&req), e))
    }
}

impl<L: Link> ObdReads for Elm<L> {
    fn obd_request_write(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError> {
        self.request_write(bytes)
    }

    fn obd_is_can(&self) -> bool {
        self.protocol().is_some_and(|p| p.is_can())
    }

    fn battery_volts(&mut self) -> Result<f32, ElmError> {
        let reply = self.command("ATRV")?;
        if let Some(fault) = reply.fault {
            return Err(ElmError::Adapter {
                command: "ATRV".into(),
                fault,
            });
        }
        reply.first_line().and_then(parse_volts).ok_or_else(|| {
            ElmError::Usage(format!("ATRV answered {:?}, not a voltage", reply.text()))
        })
    }

    fn obd_describe(&self) -> String {
        self.link().describe()
    }
}

impl<L: Link> Elm<L> {
    pub fn check_multi_frame(&mut self) -> Check {
        let check = match self.read_vin() {
            Ok(vin) => Check {
                name: "multi-frame read",
                result: CheckResult::Pass,
                detail: format!("0902 returned a full VIN ({} characters)", vin.len()),
            },
            Err(ElmError::Frame { source, .. }) => Check {
                name: "multi-frame read",
                result: CheckResult::Fail,
                detail: format!("0902 came back incomplete ({})", source.reason),
            },
            Err(ElmError::Decode { source, .. }) => Check {
                name: "multi-frame read",
                result: CheckResult::Fail,
                detail: format!("0902 came back incomplete ({source})"),
            },
            Err(e) => Check {
                name: "multi-frame read",
                result: CheckResult::Info,
                detail: format!("could not test: {e}"),
            },
        };
        if let Some(report) = self.adapter_mut() {
            report.checks.push(check.clone());
        }
        check
    }
}
