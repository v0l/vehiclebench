use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use isotp::CanId;

use crate::model::{
    Bus, DID_SYSTEM_NAME, Faults, FoundBy, Gateway, IDENTITY_DIDS, IdValue, Identity, Module,
    NameFrom, Progress, Scan, Speaks, Stage, State, identity_label,
};
use crate::probe::{Probe, ProbeError, read_only};
use crate::profile::{ModuleEntry, ScanProfile, Session};

pub const UNKNOWN_NAME: &str = "unknown module";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub wait: Duration,
    pub read_wait: Duration,
    pub sweep: bool,
    pub sweep_29: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            wait: Duration::from_millis(100),
            read_wait: Duration::from_millis(1000),
            sweep: true,
            sweep_29: true,
        }
    }
}

const NRC_OUT_OF_RANGE: u8 = 0x31;
const NRC_SERVICE_NOT_SUPPORTED: u8 = 0x11;

struct Found {
    request: CanId,
    response: CanId,
    by: FoundBy,
    obd: bool,
    tester: Option<bool>,
}

struct Run<'a> {
    probe: &'a mut dyn Probe,
    profile: Option<&'a ScanProfile>,
    opts: Options,
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(Progress),
    requests: usize,
    notes: Vec<String>,
}

fn partner(response: CanId) -> Option<CanId> {
    isotp::obd_partner(response)
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn printable(data: &[u8]) -> String {
    let text: String = data
        .iter()
        .filter(|b| **b != 0)
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                b as char
            } else {
                '.'
            }
        })
        .collect();
    let trimmed = text.trim().to_string();
    if data
        .iter()
        .all(|b| b.is_ascii_graphic() || *b == b' ' || *b == 0 || *b == 0xFF)
    {
        trimmed
    } else {
        hex(data)
    }
}

pub fn nrc_text(code: u8) -> String {
    format!("NRC {code:02X} {}", uds::nrc_name(code))
}

impl Run<'_> {
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn report(&mut self, stage: Stage, done: usize, total: usize, at: String, found: usize) {
        (self.progress)(Progress {
            stage,
            done,
            total,
            at,
            found,
        });
    }

    fn functional(&mut self, request: &[u8]) -> Result<Vec<(CanId, Vec<u8>)>, ProbeError> {
        read_only(request, false)?;
        self.requests += 1;
        self.probe.functional(request)
    }

    fn ask(
        &mut self,
        tx: CanId,
        rx: CanId,
        request: &[u8],
        wait: Duration,
        extended_allowed: bool,
    ) -> Result<Option<Vec<u8>>, ProbeError> {
        read_only(request, extended_allowed)?;
        self.requests += 1;
        self.probe.physical(tx, rx, request, wait)
    }

    fn functional_round(&mut self, found: &mut Vec<Found>) {
        if self.probe.logical() {
            self.logical_round(found);
            return;
        }
        let mut widths = vec![self.probe.extended()];
        widths.push(!widths[0]);
        for (i, extended) in widths.into_iter().enumerate() {
            if self.stopped() {
                return;
            }
            let label = if extended { "18DB33F1" } else { "7DF" };
            self.report(Stage::Functional, i, 2, label.into(), found.len());
            match self.probe.set_functional_width(extended) {
                Ok(true) => {}
                Ok(false) => {
                    self.notes.push(format!(
                        "this adapter cannot send on {label}, so {} bit CAN was not asked",
                        if extended { 29 } else { 11 }
                    ));
                    continue;
                }
                Err(e) => {
                    self.notes.push(format!("{label}: {e}"));
                    continue;
                }
            }
            for request in [[0x01u8, 0x00], [0x3E, 0x00]] {
                if self.stopped() {
                    return;
                }
                let answers = match self.functional(&request) {
                    Ok(a) => a,
                    Err(e) => {
                        self.notes.push(format!("{label} {}: {e}", hex(&request)));
                        continue;
                    }
                };
                for (from, payload) in answers {
                    let Some(to) = partner(from) else {
                        continue;
                    };
                    let obd = payload.first() == Some(&0x41);
                    let tester = (request[0] == 0x3E).then(|| payload.first() == Some(&0x7E));
                    match found.iter_mut().find(|f| f.response == from) {
                        Some(f) => {
                            f.obd |= obd;
                            if tester.is_some() {
                                f.tester = tester;
                            }
                        }
                        None => found.push(Found {
                            request: to,
                            response: from,
                            by: FoundBy::Functional,
                            obd,
                            tester,
                        }),
                    }
                }
            }
        }
        let _ = self.probe.set_functional_width(self.probe.extended());
    }

    fn logical_round(&mut self, found: &mut Vec<Found>) {
        let label = "DoIP functional";
        for (i, request) in [[0x01u8, 0x00], [0x3E, 0x00]].into_iter().enumerate() {
            if self.stopped() {
                return;
            }
            self.report(Stage::Functional, i, 2, label.into(), found.len());
            let answers = match self.functional(&request) {
                Ok(a) => a,
                Err(e) => {
                    self.notes.push(format!("{label} {}: {e}", hex(&request)));
                    continue;
                }
            };
            for (from, payload) in answers {
                let obd = payload.first() == Some(&0x41);
                let tester = (request[0] == 0x3E).then(|| payload.first() == Some(&0x7E));
                match found.iter_mut().find(|f| f.response == from) {
                    Some(f) => {
                        f.obd |= obd;
                        if tester.is_some() {
                            f.tester = tester;
                        }
                    }
                    None => found.push(Found {
                        request: from,
                        response: from,
                        by: FoundBy::Functional,
                        obd,
                        tester,
                    }),
                }
            }
        }
    }

    fn logical_targets(&self, found: &[Found]) -> Vec<(CanId, CanId, FoundBy)> {
        let mut out: Vec<(CanId, CanId, FoundBy)> = Vec::new();
        if let Some(p) = self.profile {
            for m in &p.modules {
                if let Some(id) = isotp::logical_request(m.request_id())
                    && !out.iter().any(|(t, _, _)| *t == id)
                {
                    out.push((id, id, FoundBy::Profile));
                }
            }
        }
        out.retain(|(tx, _, _)| !found.iter().any(|f| f.request == *tx));
        out
    }

    fn targets(&self, found: &[Found]) -> Vec<(CanId, CanId, FoundBy)> {
        if self.probe.logical() {
            return self.logical_targets(found);
        }
        let mut out: Vec<(CanId, CanId, FoundBy)> = Vec::new();
        let sweep = self.opts.sweep && self.profile.is_none_or(|p| p.profile.sweep);
        let mut eleven = !self.probe.extended();
        let mut twenty_nine = self.probe.extended();
        for f in found {
            if f.response.is_extended() {
                twenty_nine = true;
            } else {
                eleven = true;
            }
        }
        if sweep && eleven {
            for n in 0..8u32 {
                out.push((
                    CanId::standard(0x7E0 + n),
                    CanId::standard(0x7E8 + n),
                    FoundBy::Sweep,
                ));
            }
        }
        if sweep && twenty_nine && self.opts.sweep_29 {
            for a in 0..=0xFFu32 {
                out.push((
                    CanId::extended(0x18DA_00F1 | (a << 8)),
                    CanId::extended(0x18DA_F100 | a),
                    FoundBy::Sweep,
                ));
            }
        }
        if let Some(p) = self.profile {
            for m in &p.modules {
                let (tx, rx) = (m.request_id(), m.response_id());
                match out.iter_mut().find(|(t, _, _)| *t == tx) {
                    Some(t) => {
                        t.1 = rx;
                        t.2 = FoundBy::Profile;
                    }
                    None => out.push((tx, rx, FoundBy::Profile)),
                }
            }
        }
        out.retain(|(tx, _, _)| !found.iter().any(|f| f.request == *tx));
        out
    }

    fn sweep(&mut self, found: &mut Vec<Found>) {
        let targets = self.targets(found);
        let total = targets.len();
        for (i, (tx, rx, by)) in targets.into_iter().enumerate() {
            if self.stopped() {
                return;
            }
            self.report(Stage::Sweep, i, total, tx.hex(), found.len());
            match self.ask(tx, rx, &[0x3E, 0x00], self.opts.wait, false) {
                Ok(Some(reply)) => found.push(Found {
                    request: tx,
                    response: rx,
                    by,
                    obd: false,
                    tester: Some(reply.first() == Some(&0x7E)),
                }),
                Ok(None) => {}
                Err(e) => self.notes.push(format!("{tx}: {e}")),
            }
        }
    }

    fn uds_did(
        &mut self,
        f: &Found,
        did: u16,
        extended: bool,
    ) -> Result<(IdValue, bool), ProbeError> {
        let req = [0x22, (did >> 8) as u8, did as u8];
        let reply = self.ask(f.request, f.response, &req, self.opts.read_wait, extended)?;
        Ok(match reply {
            None => (IdValue::NoAnswer, false),
            Some(r) if r.len() >= 3 && r[0] == 0x62 && r[1..3] == req[1..3] => {
                (IdValue::Read(printable(&r[3..])), false)
            }
            Some(r) if r.len() >= 3 && r[0] == 0x7F && r[1] == 0x22 => match r[2] {
                NRC_OUT_OF_RANGE => (IdValue::Missing, false),
                NRC_SERVICE_NOT_SUPPORTED => (IdValue::Refused(nrc_text(r[2])), true),
                n => (IdValue::Refused(nrc_text(n)), false),
            },
            Some(r) => (
                IdValue::Refused(format!("unexpected answer {}", hex(&r))),
                false,
            ),
        })
    }

    fn kwp_id(&mut self, f: &Found, did: u16) -> Result<IdValue, ProbeError> {
        let option = did as u8;
        let reply = self.ask(
            f.request,
            f.response,
            &[0x1A, option],
            self.opts.read_wait,
            false,
        )?;
        Ok(match reply {
            None => IdValue::NoAnswer,
            Some(r) if r.len() >= 2 && r[0] == 0x5A && r[1] == option => {
                IdValue::Read(printable(&r[2..]))
            }
            Some(r) if r.len() >= 3 && r[0] == 0x7F && r[2] == NRC_OUT_OF_RANGE => IdValue::Missing,
            Some(r) if r.len() >= 3 && r[0] == 0x7F => IdValue::Refused(nrc_text(r[2])),
            Some(r) => IdValue::Refused(format!("unexpected answer {}", hex(&r))),
        })
    }

    fn obd_name(&mut self, f: &Found) -> Result<Option<String>, ProbeError> {
        let reply = self.ask(
            f.request,
            f.response,
            &[0x09, 0x0A],
            self.opts.read_wait,
            false,
        )?;
        Ok(reply
            .filter(|r| r.len() > 3 && r[0] == 0x49 && r[1] == 0x0A)
            .map(|r| printable(&r[3..]))
            .filter(|s| !s.is_empty()))
    }

    fn obd_answers(&mut self, f: &Found) -> Result<bool, ProbeError> {
        let reply = self.ask(
            f.request,
            f.response,
            &[0x01, 0x00],
            self.opts.read_wait,
            false,
        )?;
        Ok(reply.is_some_and(|r| r.first() == Some(&0x41)))
    }

    fn session(&mut self, f: &Found, session: u8) -> Result<bool, ProbeError> {
        let reply = self.ask(
            f.request,
            f.response,
            &[0x10, session],
            self.opts.read_wait,
            true,
        )?;
        Ok(reply.is_some_and(|r| r.first() == Some(&0x50)))
    }

    fn tester_present(&mut self, f: &Found) {
        let _ = self.ask(
            f.request,
            f.response,
            &[0x3E, 0x00],
            self.opts.read_wait,
            false,
        );
    }

    fn identify(&mut self, f: &Found, entry: Option<&ModuleEntry>) -> Module {
        let mut notes = Vec::new();
        let mut identity = Vec::new();
        let mut speaks = None;
        let mut obd = f.obd;
        let mut ecu_name = None;
        let first = self.uds_did(f, IDENTITY_DIDS[0].0, false);
        match first {
            Ok((value, not_uds)) => {
                if not_uds || matches!(value, IdValue::NoAnswer) && f.tester != Some(true) {
                    speaks = None;
                } else {
                    speaks = Some(Speaks::Uds);
                    identity.push(Identity {
                        did: IDENTITY_DIDS[0].0,
                        label: IDENTITY_DIDS[0].1,
                        value,
                    });
                }
            }
            Err(e) => notes.push(e.to_string()),
        }
        if speaks == Some(Speaks::Uds) {
            let extended = entry.is_some_and(|e| e.session == Session::Extended);
            if extended {
                match self.session(f, 0x03) {
                    Ok(true) => notes.push(
                        "read in the extended session, as the scan profile asks, then back to default"
                            .into(),
                    ),
                    Ok(false) => notes.push(
                        "the extended session the scan profile asks for was refused; read in the default session".into(),
                    ),
                    Err(e) => notes.push(e.to_string()),
                }
                if let Some(first) = identity.first_mut()
                    && first.value.text().is_none()
                    && let Ok((v, _)) = self.uds_did(f, first.did, true)
                {
                    first.value = v;
                }
            }
            for &(did, label) in &IDENTITY_DIDS[1..] {
                if self.stopped() {
                    break;
                }
                if extended {
                    self.tester_present(f);
                }
                match self.uds_did(f, did, extended) {
                    Ok((value, _)) => identity.push(Identity { did, label, value }),
                    Err(e) => notes.push(e.to_string()),
                }
            }
            if extended {
                let _ = self.session(f, 0x01);
            }
        } else if !self.stopped() {
            match self.kwp_id(f, IDENTITY_DIDS[0].0) {
                Ok(IdValue::Read(v)) => {
                    speaks = Some(Speaks::Kwp);
                    identity.push(Identity {
                        did: IDENTITY_DIDS[0].0,
                        label: IDENTITY_DIDS[0].1,
                        value: IdValue::Read(v),
                    });
                }
                Ok(IdValue::Missing) => {
                    speaks = Some(Speaks::Kwp);
                    identity.push(Identity {
                        did: IDENTITY_DIDS[0].0,
                        label: IDENTITY_DIDS[0].1,
                        value: IdValue::Missing,
                    });
                }
                Ok(_) => {}
                Err(e) => notes.push(e.to_string()),
            }
            if speaks == Some(Speaks::Kwp) {
                for &(did, label) in &IDENTITY_DIDS[1..] {
                    if self.stopped() {
                        break;
                    }
                    match self.kwp_id(f, did) {
                        Ok(value) => identity.push(Identity { did, label, value }),
                        Err(e) => notes.push(e.to_string()),
                    }
                }
            } else {
                if !obd {
                    obd = self.obd_answers(f).unwrap_or(false);
                }
                if obd {
                    speaks = Some(Speaks::ObdOnly);
                    ecu_name = self.obd_name(f).ok().flatten();
                }
            }
        }
        if !obd && speaks != Some(Speaks::ObdOnly) && f.by == FoundBy::Functional {
            obd = f.obd;
        }
        let profile_name = entry.map(|e| e.name.clone());
        let system = identity
            .iter()
            .find(|i| i.did == DID_SYSTEM_NAME)
            .and_then(|i| i.value.text())
            .map(str::to_string)
            .or(ecu_name)
            .filter(|s| !s.is_empty());
        let (name, name_from) = match (system, &profile_name) {
            (Some(n), _) => (n, NameFrom::Ecu),
            (None, Some(p)) => (p.clone(), NameFrom::Profile),
            (None, None) => (UNKNOWN_NAME.to_string(), NameFrom::Unknown),
        };
        Module {
            request: f.request,
            response: f.response,
            name,
            name_from,
            profile_name,
            bus: String::new(),
            state: State::Ok,
            speaks: speaks.or(Some(Speaks::Unknown)),
            obd,
            found_by: f.by,
            expected: entry.is_some_and(|e| e.expected),
            identity,
            faults: None,
            faults_problem: None,
            notes,
        }
    }

    fn count_faults(&mut self, m: &mut Module) {
        let f = Found {
            request: m.request,
            response: m.response,
            by: m.found_by,
            obd: m.obd,
            tester: None,
        };
        let result = match m.speaks {
            Some(Speaks::Uds) => self.uds_count(&f),
            Some(Speaks::Kwp) => self.kwp_count(&f),
            Some(Speaks::ObdOnly) => self.obd_count(&f),
            _ => return,
        };
        match result {
            Ok(Ok(faults)) => {
                m.faults = Some(faults);
                if faults.count > 0 {
                    m.state = State::Faults;
                }
            }
            Ok(Err(problem)) => m.faults_problem = Some(problem),
            Err(e) => m.faults_problem = Some(e.to_string()),
        }
    }

    fn uds_count(&mut self, f: &Found) -> Result<Result<Faults, String>, ProbeError> {
        let mut counts = [0u32; 2];
        for (i, mask) in [0xFFu8, 0x08].into_iter().enumerate() {
            let reply = self.ask(
                f.request,
                f.response,
                &[0x19, 0x01, mask],
                self.opts.read_wait,
                false,
            )?;
            match reply {
                Some(r) if r.len() >= 6 && r[0] == 0x59 && r[1] == 0x01 => {
                    counts[i] = u32::from(u16::from_be_bytes([r[4], r[5]]));
                }
                Some(r) if r.len() >= 3 && r[0] == 0x7F => return Ok(Err(nrc_text(r[2]))),
                Some(r) => return Ok(Err(format!("unexpected answer {}", hex(&r)))),
                None => return Ok(Err("no answer to 19 01".into())),
            }
        }
        Ok(Ok(Faults {
            count: counts[0],
            confirmed: counts[1],
        }))
    }

    fn kwp_count(&mut self, f: &Found) -> Result<Result<Faults, String>, ProbeError> {
        let reply = self.ask(
            f.request,
            f.response,
            &[0x18, 0x02, 0xFF, 0x00],
            self.opts.read_wait,
            false,
        )?;
        Ok(match reply {
            Some(r) if r.len() >= 2 && r[0] == 0x58 => {
                let n = u32::from(r[1]);
                Ok(Faults {
                    count: n,
                    confirmed: n,
                })
            }
            Some(r) if r.len() >= 3 && r[0] == 0x7F => Err(nrc_text(r[2])),
            Some(r) => Err(format!("unexpected answer {}", hex(&r))),
            None => Err("no answer to 18 02".into()),
        })
    }

    fn obd_count(&mut self, f: &Found) -> Result<Result<Faults, String>, ProbeError> {
        let reply = self.ask(
            f.request,
            f.response,
            &[0x01, 0x01],
            self.opts.read_wait,
            false,
        )?;
        Ok(match reply {
            Some(r) if r.len() >= 3 && r[0] == 0x41 && r[1] == 0x01 => {
                let n = u32::from(r[2] & 0x7F);
                Ok(Faults {
                    count: n,
                    confirmed: n,
                })
            }
            Some(r) => Err(format!("unexpected answer {}", hex(&r))),
            None => Err("no answer to 01 01".into()),
        })
    }
}

fn default_bus(extended: bool) -> String {
    format!("OBD port, CAN {} bit", if extended { 29 } else { 11 })
}

fn bus_name(logical: bool, extended: bool) -> String {
    if logical {
        DOIP_BUS.to_string()
    } else {
        default_bus(extended)
    }
}

pub const DOIP_BUS: &str = "Ethernet, DoIP gateway";

fn logical_profile(p: &ScanProfile) -> ScanProfile {
    let mut out = p.clone();
    out.modules
        .retain_mut(|m| match isotp::logical_request(m.request_id()) {
            Some(id) => {
                m.request = id.hex();
                m.response = id.hex();
                true
            }
            None => false,
        });
    out
}

pub fn discover(
    probe: &mut dyn Probe,
    profile: Option<&ScanProfile>,
    opts: Options,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Scan {
    let logical = probe.logical();
    let mapped = profile.filter(|_| logical).map(logical_profile);
    let profile = mapped.as_ref().or(profile);
    let started = Instant::now();
    let link = probe.describe();
    let mut run = Run {
        probe,
        profile,
        opts,
        cancel,
        progress,
        requests: 0,
        notes: Vec::new(),
    };
    let mut found: Vec<Found> = Vec::new();
    run.functional_round(&mut found);
    if !run.stopped() {
        run.sweep(&mut found);
    }
    found.sort_by_key(|f| (f.request.is_extended(), f.request.raw()));
    let mut modules: Vec<Module> = Vec::new();
    let total = found.len();
    for (i, f) in found.iter().enumerate() {
        if run.stopped() {
            break;
        }
        run.report(Stage::Identity, i, total, f.request.hex(), total);
        let entry = profile.and_then(|p| p.entry(f.request));
        modules.push(run.identify(f, entry));
    }
    let total = modules.len();
    for (i, m) in modules.iter_mut().enumerate() {
        if run.stopped() {
            break;
        }
        run.report(Stage::Faults, i, total, m.request.hex(), total);
        run.count_faults(m);
    }
    let cancelled = run.stopped();
    let mut vin = None;
    for m in &modules {
        if let Some(v) = m.id(crate::model::DID_VIN)
            && v.len() == 17
        {
            vin = Some(v.to_string());
            break;
        }
    }
    let mut buses: Vec<Bus> = Vec::new();
    let mut gateways = Vec::new();
    if let Some(p) = profile {
        buses = p
            .buses
            .iter()
            .map(|b| Bus {
                name: b.name.clone(),
                note: b.note.clone(),
            })
            .collect();
        gateways = p
            .gateways
            .iter()
            .map(|g| Gateway {
                name: g.name.clone(),
                from: g.from.clone(),
                to: g.to.clone(),
            })
            .collect();
    }
    for m in &mut modules {
        let named = profile
            .and_then(|p| p.entry(m.request))
            .and_then(|e| e.bus.clone());
        m.bus = named
            .or_else(|| profile.and_then(|p| p.first_bus().map(str::to_string)))
            .unwrap_or_else(|| bus_name(logical, m.request.is_extended()));
    }
    if !cancelled && let Some(p) = profile {
        for e in p.modules.iter().filter(|e| e.expected) {
            if modules.iter().any(|m| m.request == e.request_id()) {
                continue;
            }
            modules.push(Module {
                request: e.request_id(),
                response: e.response_id(),
                name: e.name.clone(),
                name_from: NameFrom::Profile,
                profile_name: Some(e.name.clone()),
                bus: e
                    .bus
                    .clone()
                    .or_else(|| p.first_bus().map(str::to_string))
                    .unwrap_or_else(|| bus_name(logical, e.request_id().is_extended())),
                state: State::NoAnswer,
                speaks: None,
                obd: false,
                found_by: FoundBy::Profile,
                expected: true,
                identity: Vec::new(),
                faults: None,
                faults_problem: None,
                notes: vec!["listed in the scan profile, did not answer".into()],
            });
        }
    }
    modules.sort_by_key(|m| (m.request.is_extended(), m.request.raw()));
    for m in &modules {
        if !buses.iter().any(|b| b.name == m.bus) {
            buses.push(Bus {
                name: m.bus.clone(),
                note: if profile.is_some() {
                    String::new()
                } else {
                    "the bus the adapter reached".into()
                },
            });
        }
    }
    if buses.is_empty() {
        buses.push(Bus {
            name: bus_name(logical, run.probe.extended()),
            note: "the bus the adapter reached".into(),
        });
    }
    run.probe.finish();
    let found_count = modules.iter().filter(|m| m.answered()).count();
    if !cancelled {
        run.report(Stage::Done, total, total, String::new(), found_count);
    }
    Scan {
        link,
        profile: profile.map(|p| p.profile.id.clone()),
        vin,
        buses,
        gateways,
        modules,
        cancelled,
        notes: run.notes,
        requests: run.requests,
        millis: started.elapsed().as_millis() as u64,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ModuleCode {
    pub code: String,
    pub status: Option<u8>,
    pub meaning: String,
}

pub fn read_codes(
    probe: &mut dyn Probe,
    module: &Module,
    wait: Duration,
) -> Result<Vec<ModuleCode>, String> {
    let (tx, rx) = (module.request, module.response);
    let request: &[u8] = match module.speaks {
        Some(Speaks::Uds) => &[0x19, 0x02, 0xFF],
        Some(Speaks::Kwp) => &[0x18, 0x02, 0xFF, 0x00],
        Some(Speaks::ObdOnly) => &[0x03],
        _ => return Err("this module did not say which protocol it speaks".into()),
    };
    read_only(request, false).map_err(|e| e.to_string())?;
    let reply = probe
        .physical(tx, rx, request, wait)
        .map_err(|e| e.to_string())?;
    probe.finish();
    let Some(r) = reply else {
        return Err("no answer".into());
    };
    if r.first() == Some(&0x7F) {
        return Err(r.get(2).map(|n| nrc_text(*n)).unwrap_or_default());
    }
    let meaning = |c: obd::Dtc| obd::dtc_meaning(c).text();
    match module.speaks {
        Some(Speaks::Uds) => {
            let list =
                uds::parse_dtc_list(r.get(2..).unwrap_or_default()).map_err(|e| e.to_string())?;
            Ok(list
                .records
                .iter()
                .map(|d| ModuleCode {
                    code: d.dtc.to_string(),
                    status: Some(d.status.0),
                    meaning: meaning(d.dtc.code()),
                })
                .collect())
        }
        Some(Speaks::Kwp) => {
            let n = usize::from(*r.get(1).unwrap_or(&0));
            Ok(r.get(2..)
                .unwrap_or_default()
                .chunks(3)
                .take(n)
                .filter(|c| c.len() == 3)
                .map(|c| {
                    let d = obd::Dtc::from_bytes(c[0], c[1]);
                    ModuleCode {
                        code: d.to_string(),
                        status: Some(c[2]),
                        meaning: meaning(d),
                    }
                })
                .collect())
        }
        _ => {
            let codes = obd::decode_dtcs(0x03, &[r], true).map_err(|e| e.to_string())?;
            Ok(codes
                .into_iter()
                .map(|d| ModuleCode {
                    code: d.to_string(),
                    status: None,
                    meaning: meaning(d),
                })
                .collect())
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ModuleReading {
    pub pid: u8,
    pub name: String,
    pub value: f64,
    pub unit: String,
}

pub fn read_live(
    probe: &mut dyn Probe,
    module: &Module,
    wait: Duration,
    most: usize,
) -> Result<Vec<ModuleReading>, String> {
    if !module.obd {
        return Err("this module does not answer OBD service 01".into());
    }
    let (tx, rx) = (module.request, module.response);
    let ask = |probe: &mut dyn Probe, req: [u8; 2]| -> Result<Option<Vec<u8>>, String> {
        read_only(&req, false).map_err(|e| e.to_string())?;
        probe
            .physical(tx, rx, &req, wait)
            .map_err(|e| e.to_string())
    };
    let mut supported = Vec::new();
    let mut base = 0u8;
    while let Some(r) = ask(probe, [0x01, base])? {
        let Ok(data) = obd::pid_data(0x01, base, &r) else {
            break;
        };
        let more = obd::supported_from_bitmap(base, data);
        let next = base.wrapping_add(0x20);
        let go_on = more.contains(&next) && base < 0xE0;
        supported.extend(more);
        if !go_on {
            break;
        }
        base = next;
    }
    let mut out = Vec::new();
    for pid in supported
        .into_iter()
        .filter(|p| !p.is_multiple_of(0x20) && obd::pid_info(*p).is_some())
        .take(most)
    {
        if let Some(r) = ask(probe, [0x01, pid])?
            && let Ok(reading) = obd::decode_pid(pid, &r)
        {
            out.push(ModuleReading {
                pid,
                name: reading.name.to_string(),
                value: reading.value,
                unit: reading.unit.to_string(),
            });
        }
    }
    probe.finish();
    Ok(out)
}

pub fn label_for(did: u16) -> &'static str {
    identity_label(did)
}
