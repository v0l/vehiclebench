use link::Link;
use obd::{
    Dtc, LegacyTest, Monitor, PID_CALIBRATION_ID, PID_CVN, PID_DRIVE_CYCLE, PID_FREEZE_DTC,
    PID_MONITOR_STATUS, Readiness, Reading, SERVICE_CURRENT_DATA, SERVICE_FREEZE_FRAME,
    SERVICE_MONITOR_TESTS, SERVICE_PENDING_DTCS, SERVICE_PERMANENT_DTCS, SERVICE_STORED_DTCS,
    SERVICE_VEHICLE_INFO, SUPPORT_PIDS, TestResult, decode_calibration_ids, decode_cvns,
    decode_drive_cycle, decode_dtcs, decode_freeze_dtc, decode_freeze_pid, decode_legacy_tests,
    decode_pid, decode_readiness, decode_tests, decode_vin, freeze_supported, pid_data, pid_info,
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

#[derive(Clone, Debug, PartialEq)]
pub struct FreezeFrame {
    pub ecu: EcuId,
    pub frame: u8,
    pub dtc: Option<Dtc>,
    pub readings: Vec<Reading>,
    pub unread: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EcuReadiness {
    pub ecu: EcuId,
    pub status: Readiness,
    pub this_cycle: Option<Vec<Monitor>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EcuTests {
    pub ecu: EcuId,
    pub results: Vec<TestResult>,
    pub legacy: Vec<LegacyTest>,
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

type BytesDecoder<'a> = dyn Fn(&[u8]) -> Result<Vec<u8>, obd::DecodeError> + 'a;
type BitmapDecoder<'a> = dyn Fn(u8, &[u8]) -> Result<Vec<u8>, obd::DecodeError> + 'a;

fn per_ecu<O: ObdReads + ?Sized, T>(
    obd: &mut O,
    req: &[u8],
    decode: impl Fn(&[u8]) -> Result<T, obd::DecodeError>,
) -> Result<Vec<(EcuId, T)>, ElmError> {
    let command = hex_command(req);
    let mut out: Vec<(EcuId, T)> = Vec::new();
    for m in obd.request_or_empty(req)? {
        if out.iter().any(|(e, _)| *e == m.ecu) {
            continue;
        }
        let v = decode(&m.payload).map_err(|e| decode_err(&command, e))?;
        out.push((m.ecu, v));
    }
    Ok(out)
}

pub trait ObdReads {
    fn obd_request_write(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError>;
    fn obd_is_can(&self) -> bool;
    fn battery_volts(&mut self) -> Result<f32, ElmError>;
    fn obd_describe(&self) -> String;

    fn obd_request(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError> {
        let describe = self.obd_describe();
        if let Some(&sid) = bytes.first()
            && OBD_WRITE_SERVICES.contains(&sid)
        {
            let reason = format!(
                "mode {sid:02X} is a write to the car; writes go only through the write gate, which needs a confirmation for one control unit"
            );
            crate::logged::refused_request(&describe, bytes, &reason);
            return Err(ElmError::Usage(reason));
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

    fn per_ecu_bytes(
        &mut self,
        req: &[u8],
        decode: &BytesDecoder<'_>,
    ) -> Result<Vec<(EcuId, Vec<u8>)>, ElmError> {
        let command = hex_command(req);
        let mut out = Vec::new();
        for m in self.request_or_empty(req)? {
            if out.iter().any(|(e, _)| *e == m.ecu) {
                continue;
            }
            let v = decode(&m.payload).map_err(|e| decode_err(&command, e))?;
            out.push((m.ecu, v));
        }
        Ok(out)
    }

    fn bitmaps(
        &mut self,
        request: &dyn Fn(u8) -> Vec<u8>,
        decode: &BitmapDecoder<'_>,
        limit: u8,
    ) -> Result<Vec<(EcuId, Vec<u8>)>, ElmError> {
        let mut out: Vec<(EcuId, Vec<u8>)> = Vec::new();
        let mut base = 0u8;
        loop {
            let asked: Vec<EcuId> = if base == 0 {
                Vec::new()
            } else {
                out.iter()
                    .filter(|(_, s)| s.contains(&base))
                    .map(|(e, _)| *e)
                    .collect()
            };
            if base != 0 && asked.is_empty() {
                break;
            }
            for (ecu, ids) in self.per_ecu_bytes(&request(base), &|p| decode(base, p))? {
                if base != 0 && !asked.contains(&ecu) {
                    continue;
                }
                match out.iter_mut().find(|(e, _)| *e == ecu) {
                    Some((_, s)) => s.extend(ids),
                    None => out.push((ecu, ids)),
                }
            }
            if base >= limit {
                break;
            }
            base += 0x20;
        }
        out.sort_by_key(|(e, _)| *e);
        Ok(out)
    }

    fn read_freeze_frames(&mut self, frame: u8) -> Result<Vec<FreezeFrame>, ElmError> {
        let supported = self.bitmaps(
            &|base| vec![SERVICE_FREEZE_FRAME, base, frame],
            &|base, p| freeze_supported(frame, base, p),
            0x40,
        )?;
        let mut out = Vec::new();
        for (ecu, pids) in supported {
            let dtc_req = [SERVICE_FREEZE_FRAME, PID_FREEZE_DTC, frame];
            let dtc = per_ecu(self, &dtc_req, |p| decode_freeze_dtc(frame, p))?
                .into_iter()
                .find(|(e, _)| *e == ecu)
                .and_then(|(_, d)| d);
            let mut readings = Vec::new();
            let mut unread = Vec::new();
            for pid in pids {
                if pid.is_multiple_of(0x20) || pid == PID_FREEZE_DTC {
                    continue;
                }
                if pid_info(pid).is_none() {
                    unread.push(pid);
                    continue;
                }
                let req = [SERVICE_FREEZE_FRAME, pid, frame];
                let got = per_ecu(self, &req, |p| decode_freeze_pid(pid, frame, p))?;
                match got.into_iter().find(|(e, _)| *e == ecu) {
                    Some((_, r)) => readings.push(r),
                    None => unread.push(pid),
                }
            }
            out.push(FreezeFrame {
                ecu,
                frame,
                dtc,
                readings,
                unread,
            });
        }
        Ok(out)
    }

    fn read_readiness(&mut self) -> Result<Vec<EcuReadiness>, ElmError> {
        let req = [SERVICE_CURRENT_DATA, PID_MONITOR_STATUS];
        let status = per_ecu(self, &req, decode_readiness)?;
        if status.is_empty() {
            return Err(ElmError::Adapter {
                command: hex_command(&req),
                fault: Fault::NoData,
            });
        }
        let cycle_req = [SERVICE_CURRENT_DATA, PID_DRIVE_CYCLE];
        let cycles = self.per_ecu_bytes(&cycle_req, &|p| {
            obd::pid_data(SERVICE_CURRENT_DATA, PID_DRIVE_CYCLE, p).map(|_| p.to_vec())
        })?;
        let mut out = Vec::new();
        for (ecu, status) in status {
            let this_cycle = match cycles.iter().find(|(e, _)| *e == ecu) {
                Some((_, p)) => Some(
                    decode_drive_cycle(p, status.ignition)
                        .map_err(|e| decode_err(&hex_command(&cycle_req), e))?,
                ),
                None => None,
            };
            out.push(EcuReadiness {
                ecu,
                status,
                this_cycle,
            });
        }
        out.sort_by_key(|r| r.ecu);
        Ok(out)
    }

    fn read_tests(&mut self) -> Result<Vec<EcuTests>, ElmError> {
        let can = self.obd_is_can();
        let supported = self.bitmaps(
            &|base| vec![SERVICE_MONITOR_TESTS, base],
            &|base, p| {
                obd::check_negative(SERVICE_MONITOR_TESTS, p)?;
                if p.len() < 6 || p[0] != 0x46 || p[1] != base {
                    return Err(obd::DecodeError::WrongReply {
                        service: SERVICE_MONITOR_TESTS,
                        pid: base,
                        got: p.to_vec(),
                    });
                }
                Ok(supported_from_bitmap(base, &p[2..6]))
            },
            if can { 0xE0 } else { 0x00 },
        )?;
        let mut out = Vec::new();
        for (ecu, ids) in supported {
            let mut tests = EcuTests {
                ecu,
                results: Vec::new(),
                legacy: Vec::new(),
            };
            for id in ids.into_iter().filter(|i| !i.is_multiple_of(0x20)) {
                let req = [SERVICE_MONITOR_TESTS, id];
                let command = hex_command(&req);
                let mine: Vec<Vec<u8>> = self
                    .request_or_empty(&req)?
                    .into_iter()
                    .filter(|m| m.ecu == ecu)
                    .map(|m| m.payload)
                    .collect();
                if mine.is_empty() {
                    continue;
                }
                if can {
                    for p in &mine {
                        tests
                            .results
                            .extend(decode_tests(p).map_err(|e| decode_err(&command, e))?);
                    }
                } else {
                    tests
                        .legacy
                        .extend(decode_legacy_tests(&mine).map_err(|e| decode_err(&command, e))?);
                }
            }
            out.push(tests);
        }
        Ok(out)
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
