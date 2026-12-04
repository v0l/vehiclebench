use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use can_net_sim::Runner;
use canif::BoxedChannel;
use doip::DoipChannel;
use elm::{AdapterReport, CanObd, Elm, ElmError, Message, ObdReads, Timeouts};
use elm_sim::{CanEcuHandle, Replay};
use j2534::IsoTpChannel;
use link::{Link, Recording};
use linkopen::{Carrier, LinkSpec, SimOptions};
use xtool::XtoolChannel;

pub use linkopen::LINK_HELP;

pub const BLE_SCAN: Duration = Duration::from_secs(5);

pub enum Port {
    Elm(Box<Elm<Box<dyn Link>>>),
    Xtool(Box<CanObd<XtoolChannel>>),
    J2534(Box<CanObd<IsoTpChannel>>),
    Doip(Box<CanObd<DoipChannel>>),
    Can(Box<CanObd<BoxedChannel>>),
}

macro_rules! each {
    ($self:expr, $p:ident => $body:expr) => {
        match $self {
            Port::Elm($p) => $body,
            Port::Xtool($p) => $body,
            Port::J2534($p) => $body,
            Port::Doip($p) => $body,
            Port::Can($p) => $body,
        }
    };
}

impl ObdReads for Port {
    fn obd_request_write(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ElmError> {
        each!(self, p => p.obd_request_write(bytes))
    }
    fn obd_is_can(&self) -> bool {
        each!(self, p => p.obd_is_can())
    }
    fn battery_volts(&mut self) -> Result<f32, ElmError> {
        each!(self, p => p.battery_volts())
    }
    fn obd_describe(&self) -> String {
        each!(self, p => p.obd_describe())
    }
}

impl Port {
    pub fn protocol(&self) -> String {
        match self {
            Port::Elm(e) => e.protocol().map(ToString::to_string).unwrap_or_default(),
            Port::Xtool(o) => o.protocol().to_string(),
            Port::J2534(o) => o.protocol().to_string(),
            Port::Doip(o) => o.protocol().to_string(),
            Port::Can(o) => o.protocol().to_string(),
        }
    }
}

pub enum Keep {
    None,
    Xtool(Box<linkopen::xtool::Opened>),
    J2534(Box<linkopen::j2534::Opened>),
}

pub struct Conn {
    pub port: Option<Port>,
    pub link: String,
    pub network: Option<String>,
    pub mark: Option<usize>,
    pub handshake: usize,
    pub last: Option<Instant>,
    pub keep: Keep,
    lines: Option<Recording>,
    sim: Option<elm_sim::SimHandle>,
    can_ecu: Option<CanEcuHandle>,
    runner: Option<Runner>,
    replay: Option<JoinHandle<Replay>>,
    doip_sim: Option<doip_sim::SimHandle>,
}

impl Conn {
    pub fn can_record(&self) -> bool {
        self.lines.is_some()
    }

    pub fn recorded(&self) -> Vec<String> {
        self.lines
            .as_ref()
            .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .unwrap_or_default()
    }

    pub fn report(&self) -> Option<AdapterReport> {
        match (&self.port, &self.keep) {
            (Some(Port::Elm(e)), _) => e.adapter().cloned(),
            (_, Keep::Xtool(x)) => Some(xtool::adapter_report(&x.vci)),
            (_, Keep::J2534(j)) => Some(j2534::adapter_report(&j.device)),
            _ => None,
        }
    }

    pub fn close(mut self) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some(Port::Elm(mut elm)) = self.port.take() {
            let _ = elm.close();
        }
        drop(self.sim.take());
        drop(self.can_ecu.take());
        drop(self.doip_sim.take());
        if let Some(r) = self.runner.take() {
            r.stop();
        }
        if let Some(h) = self.replay.take()
            && let Ok(r) = h.join()
            && !r.misses.is_empty()
        {
            notes.push(format!(
                "the replay log had no answer for {}",
                r.misses.join(", ")
            ));
        }
        notes
    }
}

pub fn timeouts() -> Timeouts {
    Timeouts::default()
}

pub fn parse_link(text: &str) -> Result<LinkSpec, String> {
    LinkSpec::parse(text.trim())
}

pub fn is_simulated(spec: &LinkSpec) -> bool {
    match spec {
        LinkSpec::Sim { .. }
        | LinkSpec::SimNet { .. }
        | LinkSpec::SimNetCan { .. }
        | LinkSpec::SimCan
        | LinkSpec::SimKline
        | LinkSpec::Replay { .. } => true,
        LinkSpec::Xtool(x) => matches!(x.target, linkopen::xtool::XtoolTarget::Sim { .. }),
        LinkSpec::Doip(d) => matches!(d.at, linkopen::doip::Where::Sim { .. }),
        LinkSpec::J2534(j) => j.device == "sim",
        _ => false,
    }
}

fn sim_options() -> SimOptions {
    SimOptions {
        allow_clear: false,
        volts: None,
        record: true,
        flash_faults: Vec::new(),
    }
}

pub fn establish(text: &str) -> Result<(Conn, String), (String, Vec<String>)> {
    let spec = parse_link(text).map_err(|e| (e, Vec::new()))?;
    let mut opened =
        linkopen::open(&spec, BLE_SCAN, &sim_options()).map_err(|e| (e.to_string(), Vec::new()))?;
    opened = opened.record();
    let expected_network = opened
        .network
        .as_ref()
        .map(|r| r.with(|n| n.file.network.name.clone()));
    let mut conn = Conn {
        port: None,
        link: text.trim().to_string(),
        network: expected_network,
        mark: None,
        handshake: 0,
        last: None,
        keep: Keep::None,
        lines: opened.recording.take(),
        sim: opened.sim.take(),
        can_ecu: opened.can_ecu.take(),
        runner: opened.network.take(),
        replay: opened.replay.take(),
        doip_sim: None,
    };
    let first = timeouts().command;
    let started = match opened.carrier {
        Carrier::Elm(link) => {
            let mut elm = Elm::with_timeouts(link, timeouts());
            let r = (|| -> Result<(), ElmError> {
                elm.initialize()?;
                elm.detect_protocol()?;
                Ok(())
            })();
            let port = Port::Elm(Box::new(elm));
            r.map(|_| port)
        }
        Carrier::Xtool(x) => {
            let result = linkopen::xtool::open_obd(&x, first);
            conn.network = conn.network.take().or_else(|| network_of_xtool(&x));
            conn.keep = Keep::Xtool(x);
            result.map(|o| Port::Xtool(Box::new(o)))
        }
        Carrier::J2534(j) => {
            let result = linkopen::j2534::open_obd(&j, first);
            conn.keep = Keep::J2534(j);
            result.map(|o| Port::J2534(Box::new(o)))
        }
        Carrier::Doip(d) => {
            let (obd, sim) = linkopen::doip::open_obd(*d, first);
            conn.doip_sim = sim;
            Ok(Port::Doip(Box::new(obd)))
        }
        Carrier::Can(bus) => {
            let bitrate = opened.can_bitrate;
            let through = bus.describe();
            canif::open_obd(bus, bitrate, &through, first).map(|o| Port::Can(Box::new(o)))
        }
        Carrier::Kline(_) => {
            conn.close();
            return Err((
                "a K-line cable carries only the kwp commands, which this server does not serve; scan, read_dtc and live_data need an ELM327 or STN adapter, CAN or J2534".into(),
                Vec::new(),
            ));
        }
    };
    match started {
        Ok(port) => {
            conn.handshake = conn.recorded().len();
            let protocol = port.protocol();
            conn.port = Some(port);
            Ok((conn, protocol))
        }
        Err(e) => {
            let notes = conn.close();
            Err((e.to_string(), notes))
        }
    }
}

fn network_of_xtool(x: &linkopen::xtool::Opened) -> Option<String> {
    linkopen::xtool::network_name(x)
}

pub fn pace(last: &mut Option<Instant>, gap: Duration) {
    if let Some(at) = *last {
        let since = at.elapsed();
        if since < gap {
            std::thread::sleep(gap - since);
        }
    }
    *last = Some(Instant::now());
}
