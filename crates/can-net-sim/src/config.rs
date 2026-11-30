use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use isotp::CanId;
use obd::Dtc;
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(l) => write!(f, "line {l}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkFile {
    #[serde(default)]
    pub network: NetworkInfo,
    #[serde(default, rename = "bus")]
    pub buses: Vec<BusConfig>,
    #[serde(default, rename = "module")]
    pub modules: Vec<ModuleConfig>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct NetworkInfo {
    pub name: String,
    pub description: String,
    pub tester_bus: Option<String>,
    pub seed: u64,
}

impl Default for NetworkInfo {
    fn default() -> Self {
        NetworkInfo {
            name: String::new(),
            description: String::new(),
            tester_bus: None,
            seed: 1,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BusConfig {
    pub name: String,
    pub bitrate: u32,
    pub errors: ErrorConfig,
}

impl Default for BusConfig {
    fn default() -> Self {
        BusConfig {
            name: "main".into(),
            bitrate: 500_000,
            errors: ErrorConfig::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ErrorConfig {
    pub drop_rate: f64,
    pub delay_rate: f64,
    pub delay_ms: f64,
    pub corrupt_rate: f64,
    pub corrupt_ids: Vec<String>,
    pub sequence_rate: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleKind {
    Engine,
    Transmission,
    Abs,
    Airbag,
    Body,
    Gateway,
    Other,
}

impl ModuleKind {
    pub fn name(self) -> &'static str {
        match self {
            ModuleKind::Engine => "engine",
            ModuleKind::Transmission => "transmission",
            ModuleKind::Abs => "abs",
            ModuleKind::Airbag => "airbag",
            ModuleKind::Body => "body",
            ModuleKind::Gateway => "gateway",
            ModuleKind::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Obd,
    Uds,
    Kwp,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ModuleConfig {
    pub name: String,
    pub kind: ModuleKind,
    pub bus: Option<String>,
    pub request_id: String,
    pub response_id: String,
    pub functional_id: Option<String>,
    pub protocols: Vec<Protocol>,
    pub online: bool,
    pub sessions: Vec<u8>,
    pub s3_ms: f64,
    pub p2_ms: f64,
    pub p2_star_ms: f64,
    pub answer_delay_ms: f64,
    pub pending_count: u32,
    pub pending_interval_ms: Option<f64>,
    pub refuse_clear: bool,
    pub clear_needs_extended: bool,
    pub security: Option<SecurityConfig>,
    pub block_size: u8,
    pub st_min: u8,
    pub n_as_ms: f64,
    pub n_bs_ms: f64,
    pub n_cr_ms: f64,
    pub max_wait: u32,
    pub fc_waits: u32,
    pub drop_flow_control: bool,
    pub pad: bool,
    pub padding: u8,
    pub vin: Option<String>,
    pub ecu_name: Option<String>,
    pub calibration_ids: Vec<String>,
    pub cvns: Vec<String>,
    #[serde(rename = "signal")]
    pub signals: Vec<SignalConfig>,
    #[serde(rename = "did")]
    pub dids: Vec<DidConfig>,
    #[serde(rename = "routine")]
    pub routines: Vec<RoutineConfig>,
    #[serde(rename = "dtc")]
    pub dtcs: Vec<DtcConfig>,
    #[serde(rename = "pid")]
    pub pids: Vec<PidConfig>,
    #[serde(rename = "broadcast")]
    pub broadcasts: Vec<BroadcastConfig>,
    pub gateway: Option<GatewayConfig>,
    pub readiness: Option<ReadinessConfig>,
    #[serde(rename = "test")]
    pub tests: Vec<TestConfig>,
    pub flash: Option<FlashConfig>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FlashConfig {
    pub start: u32,
    pub size: u32,
    pub block: u16,
    pub session: u8,
    pub erase_pending: u32,
    pub check_pending: u32,
    pub ident: String,
    pub fill_seed: u32,
    pub security: SecurityConfig,
    pub faults: FlashFaults,
}

impl Default for FlashConfig {
    fn default() -> Self {
        FlashConfig {
            start: 0x0008_0000,
            size: 4096,
            block: 258,
            session: 2,
            erase_pending: 1,
            check_pending: 0,
            ident: "SIMFLASH01".into(),
            fill_seed: 7,
            security: SecurityConfig {
                level: 0x11,
                algorithm: "add".into(),
                constant: 0x1357_9BDF,
                seed: 0x2468_ACE0,
                session: 2,
            },
            faults: FlashFaults::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FlashFaults {
    pub drop_block: Option<u32>,
    pub power_loss_block: Option<u32>,
    pub power_back_ms: Option<u32>,
    pub refuse_routine: Option<u16>,
    pub stuck_byte: Option<u32>,
    pub blind_check: bool,
}

impl Default for ModuleConfig {
    fn default() -> Self {
        ModuleConfig {
            name: String::new(),
            kind: ModuleKind::Other,
            bus: None,
            request_id: String::new(),
            response_id: String::new(),
            functional_id: None,
            protocols: vec![Protocol::Obd, Protocol::Uds],
            online: true,
            sessions: vec![1, 3],
            s3_ms: 5000.0,
            p2_ms: 50.0,
            p2_star_ms: 2000.0,
            answer_delay_ms: 1.0,
            pending_count: 0,
            pending_interval_ms: None,
            refuse_clear: false,
            clear_needs_extended: false,
            security: None,
            block_size: 0,
            st_min: 0,
            n_as_ms: 1000.0,
            n_bs_ms: 1000.0,
            n_cr_ms: 1000.0,
            max_wait: 10,
            fc_waits: 0,
            drop_flow_control: false,
            pad: true,
            padding: 0xAA,
            vin: None,
            ecu_name: None,
            calibration_ids: Vec::new(),
            cvns: Vec::new(),
            signals: Vec::new(),
            dids: Vec::new(),
            routines: Vec::new(),
            dtcs: Vec::new(),
            pids: Vec::new(),
            broadcasts: Vec::new(),
            gateway: None,
            readiness: None,
            tests: Vec::new(),
            flash: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum IgnitionConfig {
    #[default]
    Spark,
    Compression,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ReadinessConfig {
    pub ignition: IgnitionConfig,
    pub supported: Vec<String>,
    pub incomplete: Vec<String>,
    pub this_cycle: Option<Vec<String>>,
}

impl ReadinessConfig {
    pub fn setup(&self) -> obd::MonitorSetup {
        let ids = |list: &[String]| -> Vec<obd::MonitorId> {
            list.iter()
                .filter_map(|s| obd::MonitorId::from_key(s))
                .collect()
        };
        obd::MonitorSetup {
            ignition: match self.ignition {
                IgnitionConfig::Spark => obd::Ignition::Spark,
                IgnitionConfig::Compression => obd::Ignition::Compression,
            },
            supported: ids(&self.supported),
            incomplete: ids(&self.incomplete),
            this_cycle: self.this_cycle.as_deref().map(ids),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TestConfig {
    pub mid: u8,
    pub tid: u8,
    pub uas: u8,
    pub value: f64,
    pub min: f64,
    pub max: f64,
}

impl TestConfig {
    pub fn spec(&self) -> obd::TestSpec {
        obd::TestSpec {
            mid: self.mid,
            tid: self.tid,
            uas: self.uas,
            value: self.value,
            min: self.min,
            max: self.max,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SecurityConfig {
    pub level: u8,
    pub algorithm: String,
    pub constant: u32,
    pub seed: u32,
    pub session: u8,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        SecurityConfig {
            level: 1,
            algorithm: "invert".into(),
            constant: 0,
            seed: 0x1122_3344,
            session: 3,
        }
    }
}

pub const KEY_ALGORITHMS: &[&str] = &["invert", "xor", "add", "rotate"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Constant,
    Ramp,
    Sine,
    RandomWalk,
    Follows,
    Points,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SignalConfig {
    pub name: String,
    pub kind: SignalKind,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub period_ms: f64,
    pub phase_ms: f64,
    pub step: f64,
    pub every_ms: f64,
    pub source: Option<String>,
    pub factor: f64,
    pub offset: f64,
    pub points: Vec<[f64; 2]>,
}

impl Default for SignalConfig {
    fn default() -> Self {
        SignalConfig {
            name: String::new(),
            kind: SignalKind::Constant,
            value: 0.0,
            min: 0.0,
            max: 0.0,
            period_ms: 1000.0,
            phase_ms: 0.0,
            step: 1.0,
            every_ms: 100.0,
            source: None,
            factor: 1.0,
            offset: 0.0,
            points: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DidConfig {
    pub id: String,
    pub text: Option<String>,
    pub hex: Option<String>,
    pub signal: Option<String>,
    pub bytes: u8,
    pub scale: f64,
    pub offset: f64,
    pub extended_only: bool,
    pub pending: u32,
    pub write_in_default: bool,
    pub refuse_write: bool,
    pub ignore_write: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RoutineConfig {
    pub id: String,
    pub session: u8,
    pub result: Option<String>,
    pub did: Option<String>,
    pub hex: Option<String>,
    pub refuse: bool,
}

impl Default for DidConfig {
    fn default() -> Self {
        DidConfig {
            id: String::new(),
            text: None,
            hex: None,
            signal: None,
            bytes: 2,
            scale: 1.0,
            offset: 0.0,
            extended_only: false,
            pending: 0,
            write_in_default: false,
            refuse_write: false,
            ignore_write: false,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DtcConfig {
    pub code: String,
    pub failure_type: u8,
    pub status: u8,
    pub permanent: bool,
    pub snapshot: Option<String>,
    pub freeze: Vec<FreezeConfig>,
    pub extended: Vec<ExtendedConfig>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FreezeConfig {
    pub pid: u8,
    pub value: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExtendedConfig {
    pub record: u8,
    pub hex: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PidConfig {
    pub pid: u8,
    pub signal: Option<String>,
    pub value: Option<f64>,
    pub hex: Option<String>,
    pub bytes: u8,
    pub scale: f64,
    pub offset: f64,
}

impl Default for PidConfig {
    fn default() -> Self {
        PidConfig {
            pid: 0,
            signal: None,
            value: None,
            hex: None,
            bytes: 1,
            scale: 1.0,
            offset: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ByteOrder {
    #[default]
    Little,
    Big,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BroadcastConfig {
    pub id: String,
    pub period_ms: f64,
    pub jitter_ms: f64,
    pub phase_ms: f64,
    pub dlc: u8,
    #[serde(rename = "signal")]
    pub signals: Vec<PackedSignal>,
}

impl Default for BroadcastConfig {
    fn default() -> Self {
        BroadcastConfig {
            id: String::new(),
            period_ms: 100.0,
            jitter_ms: 0.0,
            phase_ms: 0.0,
            dlc: 8,
            signals: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PackedSignal {
    pub signal: Option<String>,
    pub value: Option<f64>,
    pub start_bit: u32,
    pub length: u32,
    pub byte_order: ByteOrder,
    pub scale: f64,
    pub offset: f64,
}

impl Default for PackedSignal {
    fn default() -> Self {
        PackedSignal {
            signal: None,
            value: None,
            start_bit: 0,
            length: 8,
            byte_order: ByteOrder::Little,
            scale: 1.0,
            offset: 0.0,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GatewayConfig {
    pub buses: Vec<String>,
    pub forward: Vec<String>,
    pub delay_ms: f64,
    pub diagnostics: bool,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        GatewayConfig {
            buses: Vec::new(),
            forward: Vec::new(),
            delay_ms: 0.2,
            diagnostics: true,
        }
    }
}

pub fn parse_hex(text: &str) -> Option<Vec<u8>> {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if !t.is_ascii() || !t.len().is_multiple_of(2) {
        return None;
    }
    (0..t.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&t[i..i + 2], 16).ok())
        .collect()
}

pub fn parse_id(text: &str) -> Option<CanId> {
    CanId::parse(text)
}

impl ModuleConfig {
    pub fn request(&self) -> CanId {
        parse_id(&self.request_id).expect("validated")
    }

    pub fn response(&self) -> CanId {
        parse_id(&self.response_id).expect("validated")
    }

    pub fn functional(&self) -> CanId {
        match &self.functional_id {
            Some(t) => parse_id(t).expect("validated"),
            None if self.request().is_extended() => isotp::OBD_FUNCTIONAL_29,
            None => isotp::OBD_FUNCTIONAL_11,
        }
    }

    pub fn speaks(&self, p: Protocol) -> bool {
        self.protocols.contains(&p)
    }

    pub fn display_name(&self) -> String {
        self.ecu_name.clone().unwrap_or_else(|| self.name.clone())
    }
}

impl NetworkFile {
    pub fn bus_names(&self) -> Vec<String> {
        if self.buses.is_empty() {
            vec![BusConfig::default().name]
        } else {
            self.buses.iter().map(|b| b.name.clone()).collect()
        }
    }

    pub fn bus_configs(&self) -> Vec<BusConfig> {
        if self.buses.is_empty() {
            vec![BusConfig::default()]
        } else {
            self.buses.clone()
        }
    }

    pub fn bus_index(&self, name: Option<&str>) -> usize {
        match name {
            None => 0,
            Some(n) => self.bus_names().iter().position(|b| b == n).unwrap_or(0),
        }
    }

    pub fn tester_bus(&self) -> usize {
        self.bus_index(self.network.tester_bus.as_deref())
    }

    pub fn is_29bit(&self) -> bool {
        self.modules
            .iter()
            .find(|m| m.gateway.is_none())
            .is_some_and(|m| m.request().is_extended())
    }

    pub fn module(&self, name: &str) -> Option<&ModuleConfig> {
        self.modules.iter().find(|m| m.name == name)
    }
}

struct Locator<'a> {
    lines: Vec<&'a str>,
}

impl<'a> Locator<'a> {
    fn new(text: &'a str) -> Self {
        Locator {
            lines: text.lines().collect(),
        }
    }

    fn header(line: &str) -> Option<String> {
        let t = line.trim();
        let inner = t.strip_prefix("[[")?.split("]]").next()?;
        Some(inner.trim().to_string())
    }

    fn nth_header(&self, name: &str, n: usize, from: usize, until: usize) -> Option<usize> {
        let mut seen = 0;
        let end = until.min(self.lines.len());
        for (i, line) in self.lines.iter().enumerate().take(end).skip(from) {
            if Self::header(line).as_deref() == Some(name) {
                if seen == n {
                    return Some(i);
                }
                seen += 1;
            }
        }
        None
    }

    fn module_range(&self, m: usize) -> Option<(usize, usize)> {
        let start = self.nth_header("module", m, 0, self.lines.len())?;
        let end = self
            .nth_header("module", 0, start + 1, self.lines.len())
            .unwrap_or(self.lines.len());
        Some((start, end))
    }

    fn key_line(&self, key: &str, from: usize, until: usize) -> Option<usize> {
        let end = until.min(self.lines.len());
        for (i, line) in self.lines.iter().enumerate().take(end).skip(from) {
            let t = line.trim_start();
            if i > from && t.starts_with('[') {
                return None;
            }
            if let Some(rest) = t.strip_prefix(key)
                && rest.trim_start().starts_with('=')
            {
                return Some(i);
            }
        }
        None
    }

    fn module(&self, m: usize, key: Option<&str>) -> Option<usize> {
        let (start, end) = self.module_range(m)?;
        let found = key.and_then(|k| self.key_line(k, start, end));
        Some(found.unwrap_or(start) + 1)
    }

    fn sub(&self, m: usize, table: &str, n: usize, key: Option<&str>) -> Option<usize> {
        let (start, end) = self.module_range(m)?;
        let at = self.nth_header(&format!("module.{table}"), n, start, end)?;
        let found = key.and_then(|k| self.key_line(k, at, end));
        Some(found.unwrap_or(at) + 1)
    }

    fn bus(&self, n: usize, key: Option<&str>) -> Option<usize> {
        let at = self.nth_header("bus", n, 0, self.lines.len())?;
        let found = key.and_then(|k| self.key_line(k, at, self.lines.len()));
        Some(found.unwrap_or(at) + 1)
    }

    fn top(&self, key: &str) -> Option<usize> {
        self.key_line(key, 0, self.lines.len()).map(|l| l + 1)
    }

    fn line_of(&self, offset: usize) -> usize {
        let mut seen = 0;
        for (i, l) in self.lines.iter().enumerate() {
            seen += l.len() + 1;
            if offset < seen {
                return i + 1;
            }
        }
        self.lines.len().max(1)
    }
}

struct Checker<'a> {
    loc: Locator<'a>,
    errors: Vec<ConfigError>,
}

impl Checker<'_> {
    fn err(&mut self, line: Option<usize>, message: String) {
        self.errors.push(ConfigError { line, message });
    }
}

fn rate_ok(r: f64) -> bool {
    (0.0..=1.0).contains(&r)
}

pub fn parse(text: &str) -> Result<NetworkFile, Vec<ConfigError>> {
    let loc = Locator::new(text);
    let file: NetworkFile = match toml::from_str(text) {
        Ok(f) => f,
        Err(e) => {
            return Err(vec![ConfigError {
                line: e.span().map(|s| loc.line_of(s.start)),
                message: e.message().trim().to_string(),
            }]);
        }
    };
    let mut c = Checker {
        loc,
        errors: Vec::new(),
    };
    validate(&file, &mut c);
    if c.errors.is_empty() {
        Ok(file)
    } else {
        c.errors.sort_by_key(|e| e.line.unwrap_or(0));
        Err(c.errors)
    }
}

pub fn load(path: &Path) -> Result<NetworkFile, Vec<ConfigError>> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        vec![ConfigError {
            line: None,
            message: format!("could not read {}: {e}", path.display()),
        }]
    })?;
    parse(&text)
}

fn validate(file: &NetworkFile, c: &mut Checker) {
    let buses = file.bus_names();
    let mut seen_bus = BTreeSet::new();
    for (i, b) in file.buses.iter().enumerate() {
        if !seen_bus.insert(b.name.clone()) {
            let l = c.loc.bus(i, Some("name"));
            c.err(l, format!("bus {:?} is named twice", b.name));
        }
        if !(10_000..=1_000_000).contains(&b.bitrate) {
            let l = c.loc.bus(i, Some("bitrate"));
            c.err(
                l,
                format!("bitrate {} is outside 10000 to 1000000 bit/s", b.bitrate),
            );
        }
        let e = &b.errors;
        for (name, r) in [
            ("drop_rate", e.drop_rate),
            ("delay_rate", e.delay_rate),
            ("corrupt_rate", e.corrupt_rate),
            ("sequence_rate", e.sequence_rate),
        ] {
            if !rate_ok(r) {
                let l = c.loc.bus(i, Some(name));
                c.err(l, format!("{name} {r} is not between 0 and 1"));
            }
        }
        if e.delay_ms < 0.0 {
            let l = c.loc.bus(i, Some("delay_ms"));
            c.err(l, "delay_ms cannot be negative".into());
        }
        for id in &e.corrupt_ids {
            if parse_id(id).is_none() {
                let l = c.loc.bus(i, Some("corrupt_ids"));
                c.err(l, format!("{id:?} is not a CAN id"));
            }
        }
    }
    if let Some(t) = &file.network.tester_bus
        && !buses.contains(t)
    {
        let l = c.loc.top("tester_bus");
        c.err(
            l,
            format!(
                "tester_bus {t:?} is not a bus; buses are {}",
                buses.join(", ")
            ),
        );
    }
    if file.modules.is_empty() {
        c.err(None, "the network has no [[module]]".into());
    }
    let mut names = BTreeSet::new();
    let mut ids: BTreeMap<(usize, CanId), String> = BTreeMap::new();
    let mut widths = BTreeSet::new();
    for (m, module) in file.modules.iter().enumerate() {
        check_module(
            file,
            m,
            module,
            &buses,
            &mut names,
            &mut ids,
            &mut widths,
            c,
        );
    }
    if widths.len() > 1 {
        c.err(
            c.loc.module(0, Some("request_id")),
            "the modules mix 11 bit and 29 bit ids; one network file is one addressing scheme"
                .into(),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn check_module(
    file: &NetworkFile,
    m: usize,
    module: &ModuleConfig,
    buses: &[String],
    names: &mut BTreeSet<String>,
    ids: &mut BTreeMap<(usize, CanId), String>,
    widths: &mut BTreeSet<bool>,
    c: &mut Checker,
) {
    let at = |c: &Checker, key: &str| c.loc.module(m, Some(key));
    let label = if module.name.is_empty() {
        format!("module {}", m + 1)
    } else {
        format!("module {:?}", module.name)
    };
    if module.name.trim().is_empty() {
        let l = c.loc.module(m, None);
        c.err(l, format!("{label} has no name"));
    } else if !names.insert(module.name.clone()) {
        let l = at(c, "name");
        c.err(l, format!("{label} is named twice"));
    }
    if module.name.contains(char::is_whitespace) {
        let l = at(c, "name");
        c.err(
            l,
            format!("{label}: a name has no spaces, so the control commands can use it"),
        );
    }
    let bus = match &module.bus {
        Some(b) if !buses.contains(b) => {
            let l = at(c, "bus");
            c.err(
                l,
                format!("{label}: bus {b:?} is not one of {}", buses.join(", ")),
            );
            0
        }
        b => file.bus_index(b.as_deref()),
    };
    if let Some(g) = &module.gateway {
        check_gateway(m, &label, g, buses, c);
        return;
    }
    let req = parse_id(&module.request_id);
    let resp = parse_id(&module.response_id);
    for (key, id, text) in [
        ("request_id", req, &module.request_id),
        ("response_id", resp, &module.response_id),
    ] {
        match id {
            None => {
                let l = at(c, key);
                c.err(
                    l,
                    format!(
                        "{label}: {key} {text:?} is not an 11 bit (7E0) or 29 bit (18DA10F1) CAN id"
                    ),
                );
            }
            Some(id) => {
                widths.insert(id.is_extended());
                if let Some(other) = ids.insert((bus, id), module.name.clone()) {
                    let l = at(c, key);
                    c.err(
                        l,
                        format!("{label}: {key} {id} is already used by {other:?}"),
                    );
                }
            }
        }
    }
    if let (Some(a), Some(b)) = (req, resp)
        && a.is_extended() != b.is_extended()
    {
        let l = at(c, "response_id");
        c.err(
            l,
            format!("{label}: request_id {a} and response_id {b} differ in width"),
        );
    }
    if let Some(f) = &module.functional_id
        && parse_id(f).is_none()
    {
        let l = at(c, "functional_id");
        c.err(l, format!("{label}: functional_id {f:?} is not a CAN id"));
    }
    if module.protocols.is_empty() {
        let l = at(c, "protocols");
        c.err(
            l,
            format!("{label}: protocols is empty; use obd, uds or both"),
        );
    }
    if !module.sessions.contains(&1) {
        let l = at(c, "sessions");
        c.err(
            l,
            format!("{label}: sessions must include the default session 1"),
        );
    }
    for (key, v) in [
        ("s3_ms", module.s3_ms),
        ("p2_ms", module.p2_ms),
        ("p2_star_ms", module.p2_star_ms),
        ("n_as_ms", module.n_as_ms),
        ("n_bs_ms", module.n_bs_ms),
        ("n_cr_ms", module.n_cr_ms),
    ] {
        if v <= 0.0 {
            let l = at(c, key);
            c.err(l, format!("{label}: {key} must be above 0"));
        }
    }
    if module.answer_delay_ms < 0.0 {
        let l = at(c, "answer_delay_ms");
        c.err(l, format!("{label}: answer_delay_ms cannot be negative"));
    }
    if module.answer_delay_ms > module.p2_ms && module.pending_count == 0 {
        let l = at(c, "answer_delay_ms");
        c.err(
            l,
            format!(
                "{label}: answer_delay_ms {} is longer than p2_ms {} with no pending_count, so every answer is late",
                module.answer_delay_ms, module.p2_ms
            ),
        );
    }
    if let Some(p) = module.pending_interval_ms
        && (p <= 0.0 || p > module.p2_star_ms)
    {
        let l = at(c, "pending_interval_ms");
        c.err(
            l,
            format!(
                "{label}: pending_interval_ms {p} must be above 0 and at most p2_star_ms {}",
                module.p2_star_ms
            ),
        );
    }
    if let Some(s) = &module.security {
        if !KEY_ALGORITHMS.contains(&s.algorithm.as_str()) {
            let l = at(c, "security");
            c.err(
                l,
                format!(
                    "{label}: key algorithm {:?} is not one of the simulator algorithms {}",
                    s.algorithm,
                    KEY_ALGORITHMS.join(", ")
                ),
            );
        }
        if s.level == 0 || s.level.is_multiple_of(2) {
            let l = at(c, "security");
            c.err(
                l,
                format!(
                    "{label}: security level {} must be odd (the seed request)",
                    s.level
                ),
            );
        }
        if !module.sessions.contains(&s.session) {
            let l = at(c, "security");
            c.err(
                l,
                format!("{label}: security session {} is not in sessions", s.session),
            );
        }
    }
    if let Some(f) = &module.flash {
        check_flash(m, &label, module, f, c);
    }
    if let Some(v) = &module.vin
        && (v.len() != 17 || !v.is_ascii())
    {
        let l = at(c, "vin");
        c.err(l, format!("{label}: vin {v:?} is not 17 characters"));
    }
    if module.ecu_name.as_ref().is_some_and(|n| n.len() > 20) {
        let l = at(c, "ecu_name");
        c.err(l, format!("{label}: ecu_name is longer than 20 characters"));
    }
    for cvn in &module.cvns {
        if parse_hex(cvn).is_none_or(|b| b.len() != 4) {
            let l = at(c, "cvns");
            c.err(l, format!("{label}: cvn {cvn:?} is not 4 bytes of hex"));
        }
    }
    let signals = check_signals(m, &label, module, c);
    let need_signal = |c: &mut Checker, name: &str, line: Option<usize>| {
        if !signals.contains(name) {
            c.err(
                line,
                format!("{label}: signal {name:?} is not defined in this module"),
            );
        }
    };
    let mut dids = BTreeSet::new();
    for (n, d) in module.dids.iter().enumerate() {
        let l = c.loc.sub(m, "did", n, Some("id"));
        match u16::from_str_radix(d.id.trim_start_matches("0x"), 16) {
            Ok(id) if d.id.len() <= 6 => {
                if !dids.insert(id) {
                    c.err(l, format!("{label}: DID {id:04X} is listed twice"));
                }
            }
            _ => c.err(l, format!("{label}: DID {:?} is not a 16 bit hex id", d.id)),
        }
        let sources = [d.text.is_some(), d.hex.is_some(), d.signal.is_some()]
            .iter()
            .filter(|x| **x)
            .count();
        if sources != 1 {
            let l = c.loc.sub(m, "did", n, None);
            c.err(
                l,
                format!(
                    "{label}: DID {} needs exactly one of text, hex or signal",
                    d.id
                ),
            );
        }
        if let Some(h) = &d.hex
            && parse_hex(h).is_none_or(|b| b.is_empty())
        {
            let l = c.loc.sub(m, "did", n, Some("hex"));
            c.err(
                l,
                format!("{label}: DID {} hex {h:?} is not hex bytes", d.id),
            );
        }
        if let Some(s) = &d.signal {
            let l = c.loc.sub(m, "did", n, Some("signal"));
            need_signal(c, s, l);
            if !(1..=4).contains(&d.bytes) || d.scale == 0.0 {
                let l = c.loc.sub(m, "did", n, Some("bytes"));
                c.err(
                    l,
                    format!(
                        "{label}: DID {} needs bytes 1 to 4 and a scale other than 0",
                        d.id
                    ),
                );
            }
        }
    }
    let mut routines = BTreeSet::new();
    for (n, r) in module.routines.iter().enumerate() {
        let l = c.loc.sub(m, "routine", n, Some("id"));
        match u16::from_str_radix(r.id.trim_start_matches("0x"), 16) {
            Ok(id) if r.id.len() <= 6 => {
                if !routines.insert(id) {
                    c.err(l, format!("{label}: routine {id:04X} is listed twice"));
                }
            }
            _ => c.err(
                l,
                format!("{label}: routine {:?} is not a 16 bit hex id", r.id),
            ),
        }
        for (key, text) in [("result", &r.result), ("hex", &r.hex)] {
            if let Some(h) = text
                && parse_hex(h).is_none()
            {
                let l = c.loc.sub(m, "routine", n, Some(key));
                c.err(
                    l,
                    format!("{label}: routine {} {key} {h:?} is not hex bytes", r.id),
                );
            }
        }
        if r.did.is_some() != r.hex.is_some() {
            let l = c.loc.sub(m, "routine", n, None);
            c.err(
                l,
                format!(
                    "{label}: routine {} needs both did and hex to reset a value, or neither",
                    r.id
                ),
            );
        }
        if let Some(d) = &r.did
            && !u16::from_str_radix(d.trim_start_matches("0x"), 16)
                .is_ok_and(|id| dids.contains(&id))
        {
            let l = c.loc.sub(m, "routine", n, Some("did"));
            c.err(
                l,
                format!(
                    "{label}: routine {} resets DID {d:?}, which this module does not list",
                    r.id
                ),
            );
        }
    }
    let mut codes = BTreeSet::new();
    for (n, d) in module.dtcs.iter().enumerate() {
        let l = c.loc.sub(m, "dtc", n, Some("code"));
        match Dtc::parse(&d.code) {
            None => c.err(
                l,
                format!("{label}: DTC {:?} is not a code such as P0301", d.code),
            ),
            Some(code) => {
                if !codes.insert((code, d.failure_type)) {
                    c.err(l, format!("{label}: DTC {} is listed twice", d.code));
                }
            }
        }
        if let Some(s) = &d.snapshot
            && parse_hex(s).is_none()
        {
            let l = c.loc.sub(m, "dtc", n, Some("snapshot"));
            c.err(
                l,
                format!("{label}: DTC {} snapshot {s:?} is not hex", d.code),
            );
        }
        for e in &d.extended {
            if parse_hex(&e.hex).is_none() {
                let l = c.loc.sub(m, "dtc", n, Some("extended"));
                c.err(
                    l,
                    format!(
                        "{label}: DTC {} extended record {:02X} is not hex",
                        d.code, e.record
                    ),
                );
            }
        }
        for f in &d.freeze {
            let formula = obd::pid_info(f.pid).is_some()
                || module
                    .pids
                    .iter()
                    .any(|p| p.pid == f.pid && p.hex.is_none());
            if f.pid.is_multiple_of(0x20) || f.pid == obd::PID_FREEZE_DTC || !formula {
                let l = c.loc.sub(m, "dtc", n, Some("freeze"));
                c.err(
                    l,
                    format!(
                        "{label}: DTC {} freeze PID {:02X} has no formula here; use a PID with an SAE J1979 formula or one listed under [[module.pid]]",
                        d.code, f.pid
                    ),
                );
            }
        }
    }
    check_readiness(m, &label, module, c);
    check_tests(m, &label, module, c);
    let mut pids = BTreeSet::new();
    for (n, p) in module.pids.iter().enumerate() {
        let l = c.loc.sub(m, "pid", n, Some("pid"));
        if p.pid.is_multiple_of(0x20) || p.pid == 0x01 {
            c.err(
                l,
                format!("{label}: PID {:02X} is computed by the simulator", p.pid),
            );
        }
        if !pids.insert(p.pid) {
            c.err(l, format!("{label}: PID {:02X} is listed twice", p.pid));
        }
        let sources = [p.signal.is_some(), p.value.is_some(), p.hex.is_some()]
            .iter()
            .filter(|x| **x)
            .count();
        if sources != 1 {
            let l = c.loc.sub(m, "pid", n, None);
            c.err(
                l,
                format!(
                    "{label}: PID {:02X} needs exactly one of signal, value or hex",
                    p.pid
                ),
            );
        }
        if let Some(s) = &p.signal {
            let l = c.loc.sub(m, "pid", n, Some("signal"));
            need_signal(c, s, l);
        }
        if p.hex.is_none() {
            check_formula(m, n, &label, p, c);
        }
    }
    let mut bids = BTreeSet::new();
    for (n, b) in module.broadcasts.iter().enumerate() {
        let l = c.loc.sub(m, "broadcast", n, Some("id"));
        match parse_id(&b.id) {
            None => c.err(
                l,
                format!("{label}: broadcast id {:?} is not a CAN id", b.id),
            ),
            Some(id) => {
                if !bids.insert(id) || ids.contains_key(&(bus, id)) {
                    c.err(l, format!("{label}: broadcast id {id} is already in use"));
                }
            }
        }
        if b.period_ms <= 0.0 {
            let l = c.loc.sub(m, "broadcast", n, Some("period_ms"));
            c.err(
                l,
                format!("{label}: broadcast {} period_ms must be above 0", b.id),
            );
        }
        if b.jitter_ms < 0.0 || b.jitter_ms * 2.0 >= b.period_ms {
            let l = c.loc.sub(m, "broadcast", n, Some("jitter_ms"));
            c.err(
                l,
                format!(
                    "{label}: broadcast {} jitter_ms must be at least 0 and under half the period",
                    b.id
                ),
            );
        }
        if b.dlc > 8 {
            let l = c.loc.sub(m, "broadcast", n, Some("dlc"));
            c.err(
                l,
                format!("{label}: broadcast {} dlc {} is above 8", b.id, b.dlc),
            );
        }
        let mut used = vec![false; usize::from(b.dlc) * 8];
        for s in &b.signals {
            let l = c.loc.sub(m, "broadcast.signal", 0, None).or(l);
            if let Some(name) = &s.signal {
                need_signal(c, name, l);
            }
            if s.signal.is_some() == s.value.is_some() {
                c.err(
                    l,
                    format!(
                        "{label}: a packed signal in {} needs one of signal or value",
                        b.id
                    ),
                );
            }
            match packed_bits(s, b.dlc) {
                None => c.err(
                    l,
                    format!(
                        "{label}: packed signal at start bit {} length {} does not fit {} bytes",
                        s.start_bit, s.length, b.dlc
                    ),
                ),
                Some(bits) => {
                    for bit in bits {
                        if std::mem::replace(&mut used[bit], true) {
                            c.err(
                                l,
                                format!("{label}: packed signals in {} overlap at bit {bit}", b.id),
                            );
                            break;
                        }
                    }
                }
            }
        }
    }
}

pub fn packed_bits(s: &PackedSignal, dlc: u8) -> Option<Vec<usize>> {
    let total = usize::from(dlc) * 8;
    if s.length == 0 || s.length > 64 {
        return None;
    }
    let mut out = Vec::new();
    let mut bit = s.start_bit as usize;
    for _ in 0..s.length {
        if bit >= total {
            return None;
        }
        out.push(bit);
        match s.byte_order {
            ByteOrder::Little => bit += 1,
            ByteOrder::Big => {
                if bit.is_multiple_of(8) {
                    bit += 15;
                } else {
                    bit -= 1;
                }
            }
        }
    }
    Some(out)
}

fn check_flash(m: usize, label: &str, module: &ModuleConfig, f: &FlashConfig, c: &mut Checker) {
    let line = c.loc.module(m, None);
    let mut bad = |message: String| c.err(line, format!("{label}: flash {message}"));
    if !(16..=0x10_0000).contains(&f.size) {
        bad(format!("size {} is outside 16 to 1048576 bytes", f.size));
    }
    if u64::from(f.start) + u64::from(f.size) > 0x1_0000_0000 {
        bad("start and size run past a 32 bit address".into());
    }
    if !(3..=4095).contains(&f.block) {
        bad(format!("block {} is outside 3 to 4095 bytes", f.block));
    }
    if !module.sessions.contains(&f.session) || f.session == 1 {
        bad(format!(
            "session {} must be listed in sessions and not the default session 1",
            f.session
        ));
    }
    if f.ident.len() + 4 > f.size as usize || !f.ident.is_ascii() {
        bad("ident must be ASCII and fit before the checksum".into());
    }
    let s = &f.security;
    if !KEY_ALGORITHMS.contains(&s.algorithm.as_str()) {
        bad(format!(
            "key algorithm {:?} is not one of the simulator algorithms {}",
            s.algorithm,
            KEY_ALGORITHMS.join(", ")
        ));
    }
    if s.level == 0 || s.level.is_multiple_of(2) || s.level >= 0x7F {
        bad(format!(
            "security level {} must be odd and below 7F",
            s.level
        ));
    }
    if s.session != f.session {
        bad(format!(
            "security session {} must be the flash session {}",
            s.session, f.session
        ));
    }
    if let Some(other) = &module.security
        && other.level == s.level
    {
        bad(format!(
            "security level {} is also the module's own security level",
            s.level
        ));
    }
    if f.faults.stuck_byte.is_some_and(|b| b >= f.size) {
        bad("stuck_byte lies outside the flash".into());
    }
    if f.faults.power_back_ms == Some(0) {
        bad("power_back_ms must be above 0".into());
    }
}

fn check_readiness(m: usize, label: &str, module: &ModuleConfig, c: &mut Checker) {
    let Some(r) = &module.readiness else {
        return;
    };
    let setup = r.setup();
    let line = c.loc.module(m, None);
    let lists = [
        ("supported", Some(&r.supported)),
        ("incomplete", Some(&r.incomplete)),
        ("this_cycle", r.this_cycle.as_ref()),
    ];
    for (key, list) in lists {
        for name in list.into_iter().flatten() {
            match obd::MonitorId::from_key(name) {
                None => {
                    let known: Vec<&str> = obd::ALL_MONITORS.iter().map(|m| m.key()).collect();
                    c.err(
                        line,
                        format!(
                            "{label}: readiness {key} {name:?} is not a monitor; use one of {}",
                            known.join(", ")
                        ),
                    );
                }
                Some(id) if !setup.fits(id) => c.err(
                    line,
                    format!(
                        "{label}: readiness {key} {name:?} is not a monitor of a {} engine",
                        setup.ignition.name()
                    ),
                ),
                Some(id) if key != "supported" && !setup.supported.contains(&id) => c.err(
                    line,
                    format!("{label}: readiness {key} {name:?} is not in supported"),
                ),
                Some(_) => {}
            }
        }
    }
}

fn check_tests(m: usize, label: &str, module: &ModuleConfig, c: &mut Checker) {
    let mut seen = BTreeSet::new();
    for (n, t) in module.tests.iter().enumerate() {
        let l = c.loc.sub(m, "test", n, Some("mid"));
        if t.mid.is_multiple_of(0x20) {
            c.err(
                l,
                format!(
                    "{label}: test MID {:02X} is a support bitmap the simulator computes",
                    t.mid
                ),
            );
        }
        if !seen.insert((t.mid, t.tid)) {
            c.err(
                l,
                format!(
                    "{label}: test MID {:02X} TID {:02X} is listed twice",
                    t.mid, t.tid
                ),
            );
        }
        let l = c.loc.sub(m, "test", n, Some("uas"));
        let Some(u) = obd::uas(t.uas) else {
            c.err(
                l,
                format!(
                    "{label}: test MID {:02X} TID {:02X} unit and scaling id {:02X} is not in the SAE J1979 table",
                    t.mid, t.tid, t.uas
                ),
            );
            continue;
        };
        for (key, v) in [("value", t.value), ("min", t.min), ("max", t.max)] {
            if (u.value(u.raw(v)) - v).abs() > u.scale.abs() {
                let l = c.loc.sub(m, "test", n, Some(key));
                c.err(
                    l,
                    format!(
                        "{label}: test MID {:02X} TID {:02X} {key} {v} does not fit unit and scaling id {:02X} ({} {})",
                        t.mid,
                        t.tid,
                        t.uas,
                        if u.signed { "signed" } else { "unsigned" },
                        u.unit
                    ),
                );
            }
        }
        if t.min > t.max {
            let l = c.loc.sub(m, "test", n, Some("min"));
            c.err(
                l,
                format!(
                    "{label}: test MID {:02X} TID {:02X} min is above max",
                    t.mid, t.tid
                ),
            );
        }
    }
}

fn check_formula(m: usize, n: usize, label: &str, p: &PidConfig, c: &mut Checker) {
    if !(1..=4).contains(&p.bytes) || p.scale == 0.0 {
        let l = c.loc.sub(m, "pid", n, Some("bytes"));
        c.err(
            l,
            format!(
                "{label}: PID {:02X} needs bytes 1 to 4 and a scale other than 0",
                p.pid
            ),
        );
        return;
    }
    let Some(info) = obd::pid_info(p.pid) else {
        return;
    };
    if info.bytes != usize::from(p.bytes) {
        let l = c.loc.sub(m, "pid", n, Some("bytes"));
        c.err(
            l,
            format!(
                "{label}: PID {:02X} ({}) has {} data bytes in SAE J1979, not {}",
                p.pid, info.name, info.bytes, p.bytes
            ),
        );
        return;
    }
    let probe = p.offset + p.scale * 100.0;
    let raw = encode_unsigned(probe, p.scale, p.offset, usize::from(p.bytes));
    let mut payload = vec![0x41, p.pid];
    payload.extend(raw);
    let Ok(reading) = obd::decode_pid(p.pid, &payload) else {
        return;
    };
    if (reading.value - probe).abs() > p.scale.abs() * 1.01 + 1e-9 {
        let l = c.loc.sub(m, "pid", n, Some("scale"));
        c.err(
            l,
            format!(
                "{label}: PID {:02X} ({}) scale {} and offset {} disagree with the SAE J1979 formula",
                p.pid, info.name, p.scale, p.offset
            ),
        );
    }
}

pub fn encode_unsigned(value: f64, scale: f64, offset: f64, bytes: usize) -> Vec<u8> {
    let max = if bytes >= 8 {
        u64::MAX as f64
    } else {
        ((1u128 << (bytes * 8)) - 1) as f64
    };
    let raw = ((value - offset) / scale).round().clamp(0.0, max) as u64;
    raw.to_be_bytes()[8 - bytes..].to_vec()
}

fn check_signals(
    m: usize,
    label: &str,
    module: &ModuleConfig,
    c: &mut Checker,
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (n, s) in module.signals.iter().enumerate() {
        if !names.insert(s.name.clone()) || s.name.is_empty() {
            let l = c.loc.sub(m, "signal", n, Some("name"));
            c.err(
                l,
                format!("{label}: signal {:?} is empty or named twice", s.name),
            );
        }
        match s.kind {
            SignalKind::Ramp | SignalKind::Sine if s.period_ms <= 0.0 => {
                let l = c.loc.sub(m, "signal", n, Some("period_ms"));
                c.err(
                    l,
                    format!("{label}: signal {:?} needs period_ms above 0", s.name),
                );
            }
            SignalKind::RandomWalk if s.every_ms <= 0.0 || s.min > s.max => {
                let l = c.loc.sub(m, "signal", n, None);
                c.err(
                    l,
                    format!(
                        "{label}: signal {:?} needs every_ms above 0 and min at most max",
                        s.name
                    ),
                );
            }
            SignalKind::Points
                if s.period_ms <= 0.0
                    || s.points.len() < 2
                    || s.points.windows(2).any(|w| w[1][0] <= w[0][0]) =>
            {
                let l = c.loc.sub(m, "signal", n, Some("points"));
                c.err(
                    l,
                    format!(
                        "{label}: signal {:?} needs period_ms above 0 and at least two points with rising times",
                        s.name
                    ),
                );
            }
            SignalKind::Follows if s.source.is_none() => {
                let l = c.loc.sub(m, "signal", n, Some("kind"));
                c.err(
                    l,
                    format!("{label}: signal {:?} follows nothing; give source", s.name),
                );
            }
            _ => {}
        }
    }
    for (n, s) in module.signals.iter().enumerate() {
        let Some(src) = &s.source else { continue };
        if !names.contains(src) {
            let l = c.loc.sub(m, "signal", n, Some("source"));
            c.err(
                l,
                format!(
                    "{label}: signal {:?} follows {src:?}, which is not defined",
                    s.name
                ),
            );
            continue;
        }
        let mut at = s.name.clone();
        let mut steps = 0;
        while let Some(next) = module
            .signals
            .iter()
            .find(|x| x.name == at)
            .and_then(|x| x.source.clone())
        {
            steps += 1;
            if next == s.name || steps > module.signals.len() {
                let l = c.loc.sub(m, "signal", n, Some("source"));
                c.err(
                    l,
                    format!("{label}: signal {:?} follows itself through a loop", s.name),
                );
                break;
            }
            at = next;
        }
    }
    names
}

fn check_gateway(m: usize, label: &str, g: &GatewayConfig, buses: &[String], c: &mut Checker) {
    let l = c.loc.module(m, Some("gateway"));
    if g.buses.len() != 2 || g.buses[0] == g.buses[1] {
        c.err(l, format!("{label}: a gateway joins two different buses"));
    }
    for b in &g.buses {
        if !buses.iter().any(|x| x == b) {
            c.err(
                l,
                format!(
                    "{label}: gateway bus {b:?} is not one of {}",
                    buses.join(", ")
                ),
            );
        }
    }
    for id in &g.forward {
        if parse_id(id).is_none() {
            c.err(
                l,
                format!("{label}: gateway forward id {id:?} is not a CAN id"),
            );
        }
    }
    if g.delay_ms < 0.0 {
        c.err(l, format!("{label}: gateway delay_ms cannot be negative"));
    }
}
