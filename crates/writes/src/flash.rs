use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use calib::{BackupStore, Checksum, Definition, EcuIdentity, LimitSet, TuneRecord, sha256};
use isotp::{CanId, Transport};
use serde::{Deserialize, Serialize};
use uds::{KeyAlgorithm, UdsClient, UdsError};

use crate::function::Function;
use crate::gate::{Allow, BatteryRange, Gate, Refusal, hex};
use crate::targets::{Battery, UdsTarget, response_id};

pub const SID_READ_MEMORY: u8 = 0x23;
pub const SID_TRANSFER_DATA: u8 = 0x36;
pub const SID_TRANSFER_EXIT: u8 = 0x37;
pub const SID_ROUTINE: u8 = 0x31;
pub const SID_RESET: u8 = 0x11;
pub const BLOCK_TRIES: usize = 3;
pub const PROBE_TRIES: usize = 6;
pub const DID_HARDWARE: u16 = 0xF191;
pub const DID_SOFTWARE: u16 = 0xF188;

pub const SHIPPED_FAMILIES: &[(&str, &str)] = &[(
    "simflash.toml",
    include_str!("../../../data/flash/simflash.toml"),
)];

pub const SHIPPED_DEFINITIONS: &[(&str, &str)] = &[(
    "simflash",
    include_str!("../../../data/flash/simflash-calibration.toml"),
)];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimulatorKey {
    pub algorithm: String,
    #[serde(default)]
    pub constant: u32,
}

pub const SIMULATOR_KEYS: &[&str] = &["invert", "xor", "add", "rotate"];

impl SimulatorKey {
    fn key_for(&self, seed: u32) -> u32 {
        match self.algorithm.as_str() {
            "xor" => seed ^ self.constant,
            "add" => seed.wrapping_add(self.constant),
            "rotate" => seed.rotate_left(self.constant % 32),
            _ => !seed,
        }
    }
}

impl KeyAlgorithm for SimulatorKey {
    fn name(&self) -> &str {
        "the simulator key"
    }

    fn key(&self, _level: u8, seed: &[u8]) -> Result<Vec<u8>, String> {
        let s: [u8; 4] = seed.try_into().map_err(|_| {
            format!(
                "the seed has {} bytes, the simulator key takes 4",
                seed.len()
            )
        })?;
        Ok(self.key_for(u32::from_be_bytes(s)).to_be_bytes().to_vec())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Family {
    pub family: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub start: u32,
    pub size: u32,
    pub block: u16,
    pub session: u8,
    pub erase_routine: u16,
    pub check_routine: u16,
    pub security_level: u8,
    #[serde(default)]
    pub simulator_key: Option<SimulatorKey>,
    #[serde(default = "software_did")]
    pub software_did: u16,
    #[serde(default = "hardware_did")]
    pub hardware_did: u16,
    #[serde(default)]
    pub checksums: Vec<Checksum>,
}

fn software_did() -> u16 {
    DID_SOFTWARE
}

fn hardware_did() -> u16 {
    DID_HARDWARE
}

impl Family {
    pub fn from_toml(text: &str) -> Result<Family, String> {
        let f: Family = toml::from_str(text).map_err(|e| e.to_string())?;
        if f.size == 0 || f.block < 2 {
            return Err(format!(
                "family {}: size and block must be above 0",
                f.family
            ));
        }
        if let Some(k) = &f.simulator_key
            && !SIMULATOR_KEYS.contains(&k.algorithm.as_str())
        {
            return Err(format!(
                "family {}: {:?} is not a simulator key; only {} are known",
                f.family,
                k.algorithm,
                SIMULATOR_KEYS.join(", ")
            ));
        }
        Ok(f)
    }

    pub fn shipped() -> Vec<Family> {
        SHIPPED_FAMILIES
            .iter()
            .map(|(n, t)| Family::from_toml(t).unwrap_or_else(|e| panic!("{n}: {e}")))
            .collect()
    }

    pub fn by_name(name: &str) -> Option<Family> {
        Family::shipped()
            .into_iter()
            .find(|f| f.family.eq_ignore_ascii_case(name.trim()))
    }

    pub fn definition(&self) -> Definition {
        Definition {
            title: format!("{} flash", self.family),
            checksums: self.checksums.clone(),
            ..Definition::default()
        }
    }

    pub fn calibration(&self) -> Option<Definition> {
        SHIPPED_DEFINITIONS
            .iter()
            .find(|(n, _)| *n == self.family)
            .map(|(_, t)| Definition::from_toml(t).expect("shipped definition parses"))
    }

    pub fn function(&self) -> Function {
        Function::UdsFlash {
            family: self.family.clone(),
            start: self.start,
            size: self.size,
            session: self.session,
        }
    }

    fn key(&self) -> Result<&SimulatorKey, Refused> {
        self.simulator_key.as_ref().ok_or_else(|| {
            Refused::Family(format!(
                "no seed and key for the {} family is shipped. vehiclebench carries only the simulator's own key, never a maker algorithm",
                self.family
            ))
        })
    }

    fn alfid(&self, address: u32, size: u32) -> Vec<u8> {
        let mut out = vec![0x44];
        out.extend_from_slice(&address.to_be_bytes());
        out.extend_from_slice(&size.to_be_bytes());
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Identity,
    Checks,
    Unlock,
    Read,
    Erase,
    Transfer,
    Check,
    ReadBack,
    Reset,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Identity => "read the identity",
            Stage::Checks => "check the image",
            Stage::Unlock => "open the programming session",
            Stage::Read => "read the flash",
            Stage::Erase => "erase",
            Stage::Transfer => "transfer",
            Stage::Check => "check routine",
            Stage::ReadBack => "read back",
            Stage::Reset => "reset",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub stage: Stage,
    pub done: usize,
    pub total: usize,
}

const IDLE: u8 = 0;
const CANCELLED: u8 = 1;
const LOCKED: u8 = 2;

#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicU8>);

pub const CANCEL_REFUSED: &str = "the erase has started. Stopping now would leave the control unit without a calibration, so the write runs to the end";

impl Cancel {
    pub fn request(&self) -> Result<(), String> {
        match self
            .0
            .compare_exchange(IDLE, CANCELLED, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) | Err(CANCELLED) => Ok(()),
            Err(_) => Err(CANCEL_REFUSED.into()),
        }
    }

    pub fn requested(&self) -> bool {
        self.0.load(Ordering::SeqCst) == CANCELLED
    }

    pub fn locked(&self) -> bool {
        self.0.load(Ordering::SeqCst) == LOCKED
    }

    fn lock(&self) -> bool {
        self.0
            .compare_exchange(IDLE, LOCKED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    Gate(Refusal),
    Calib {
        rule: Option<calib::Rule>,
        text: String,
    },
    Family(String),
    Identity(String),
    Image(String),
    Link(String),
    Cancelled,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Gate(r) => write!(f, "{r}"),
            Refused::Calib { text, .. } => f.write_str(text),
            Refused::Family(e) | Refused::Identity(e) | Refused::Image(e) => f.write_str(e),
            Refused::Link(e) => write!(f, "the control unit could not be asked: {e}"),
            Refused::Cancelled => {
                f.write_str("cancelled before anything was erased; the control unit is unchanged")
            }
        }
    }
}

impl Refused {
    fn calib(e: calib::Error) -> Refused {
        let rule = match &e {
            calib::Error::Refused { rule, .. } => Some(*rule),
            _ => None,
        };
        Refused::Calib {
            rule,
            text: e.to_string(),
        }
    }

    pub fn rule(&self) -> Option<calib::Rule> {
        match self {
            Refused::Calib { rule, .. } => *rule,
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryOption {
    Retry,
    Restore,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recovery {
    pub erased: bool,
    pub restarted: bool,
    pub answering: bool,
    pub options: Vec<RecoveryOption>,
    pub backup: Option<PathBuf>,
}

impl Recovery {
    pub fn text(&self, ecu: CanId) -> String {
        if !self.erased {
            return "nothing was erased, so the control unit still holds its old calibration. Fix the cause and write again".into();
        }
        let mut out = String::from(
            "the flash was erased and the new image is not complete, so the engine will not start until a good image is written",
        );
        if self.restarted {
            out.push_str(". The control unit restarted during the write, which is what a power loss or a reset looks like");
        }
        if !self.answering {
            out.push_str(
                ". It does not answer now: check its power and the battery before anything else",
            );
        }
        out.push_str(&format!(
            ". Retry the same write, or restore the stock backup with vehiclebench ecu restore --confirm {ecu}"
        ));
        if let Some(b) = &self.backup {
            out.push_str(&format!(" (the backup is {})", b.display()));
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FlashOutcome {
    Refused(Refused),
    NotDone {
        stage: Stage,
        why: String,
        recovery: Recovery,
    },
    Done {
        sha256: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlashReport {
    pub ecu: CanId,
    pub function: Function,
    pub identity: Option<EcuIdentity>,
    pub battery: Option<f32>,
    pub session: Option<u8>,
    pub confirmed: Vec<String>,
    pub notes: Vec<String>,
    pub outcome: FlashOutcome,
}

impl FlashReport {
    fn new(ecu: CanId, function: Function) -> Self {
        FlashReport {
            ecu,
            function,
            identity: None,
            battery: None,
            session: None,
            confirmed: Vec::new(),
            notes: Vec::new(),
            outcome: FlashOutcome::Refused(Refused::Cancelled),
        }
    }

    pub fn refused(ecu: CanId, function: Function, refusal: Refusal) -> Self {
        FlashReport {
            outcome: FlashOutcome::Refused(Refused::Gate(refusal)),
            ..FlashReport::new(ecu, function)
        }
    }

    pub fn done(&self) -> bool {
        matches!(self.outcome, FlashOutcome::Done { .. })
    }

    pub fn erased(&self) -> bool {
        matches!(&self.outcome, FlashOutcome::NotDone { recovery, .. } if recovery.erased)
    }

    pub fn recovery(&self) -> Option<&Recovery> {
        match &self.outcome {
            FlashOutcome::NotDone { recovery, .. } => Some(recovery),
            _ => None,
        }
    }

    pub fn headline(&self) -> &'static str {
        match self.outcome {
            FlashOutcome::Done { .. } => "done",
            FlashOutcome::NotDone { .. } => "not done",
            FlashOutcome::Refused(_) => "not sent",
        }
    }

    pub fn text(&self) -> String {
        match &self.outcome {
            FlashOutcome::Done { sha256 } => format!(
                "done: control unit {} confirmed the erase, every block, the transfer exit and its check routine, and the read back matches the image byte for byte (sha256 {sha256})",
                self.ecu
            ),
            FlashOutcome::NotDone {
                stage,
                why,
                recovery,
            } => format!(
                "not done: {} on {} stopped at {}: {why}. {}",
                self.function,
                self.ecu,
                stage.name(),
                recovery.text(self.ecu)
            ),
            FlashOutcome::Refused(r) => {
                format!("not sent: {} on {}: {r}", self.function, self.ecu)
            }
        }
    }
}

impl fmt::Display for FlashReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadRecord {
    pub family: String,
    pub ecu: String,
    pub start: u32,
    pub size: usize,
    pub identity: EcuIdentity,
    pub identity_sha256: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EcuRead {
    pub identity: EcuIdentity,
    pub image: Vec<u8>,
    pub record: ReadRecord,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupNote {
    Kept(PathBuf),
    AlreadyKept(PathBuf),
    Different(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedRead {
    pub image: PathBuf,
    pub record: PathBuf,
    pub backup: BackupNote,
}

pub fn identity_hash(id: &EcuIdentity) -> String {
    sha256(format!("{}\n{}\n{}", id.hardware, id.software, id.vin).as_bytes())
}

pub fn record_path(image: &Path) -> PathBuf {
    let mut name = image.as_os_str().to_owned();
    name.push(".toml");
    PathBuf::from(name)
}

pub fn backup_dir(store_root: &Path, id: &EcuIdentity) -> PathBuf {
    let parts = [&id.hardware, &id.software, &id.vin];
    let name = parts
        .iter()
        .map(|p| {
            p.trim()
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '.' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("_");
    store_root.join(name)
}

pub fn save_read(read: &EcuRead, out: &Path, store_root: &Path) -> Result<SavedRead, String> {
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(out, &read.image).map_err(|e| format!("{}: {e}", out.display()))?;
    let record = record_path(out);
    let text = toml::to_string(&read.record).map_err(|e| e.to_string())?;
    std::fs::write(&record, text).map_err(|e| format!("{}: {e}", record.display()))?;
    let store = BackupStore::new(store_root);
    let dir = backup_dir(store_root, &read.identity);
    let existed = dir.join("stock.bin").exists();
    let backup = match store.save(&read.identity, &read.image) {
        Ok(_) if existed => BackupNote::AlreadyKept(dir),
        Ok(_) => BackupNote::Kept(dir),
        Err(e) => BackupNote::Different(e.to_string()),
    };
    Ok(SavedRead {
        image: out.to_path_buf(),
        record,
        backup,
    })
}

fn uds_text(e: &UdsError) -> String {
    e.to_string()
}

fn text_did(raw: Vec<u8>) -> String {
    String::from_utf8_lossy(&raw)
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string()
}

pub fn read_identity<T: Transport>(
    client: &mut UdsClient<T>,
    family: &Family,
) -> Result<EcuIdentity, String> {
    let mut get = |did: u16, what: &str| {
        client
            .read_did(did)
            .map(text_did)
            .map_err(|e| format!("the {what} ({did:04X}) could not be read: {}", uds_text(&e)))
    };
    let hardware = get(family.hardware_did, "hardware number")?;
    let software = get(family.software_did, "software number")?;
    let vin = get(uds::DID_VIN, "VIN")?;
    let id = EcuIdentity {
        hardware,
        software,
        vin,
    };
    for (name, v) in [
        ("hardware number", &id.hardware),
        ("software number", &id.software),
        ("VIN", &id.vin),
    ] {
        if v.is_empty() {
            return Err(format!("the control unit answered an empty {name}"));
        }
    }
    Ok(id)
}

fn unlock<T: Transport>(client: &mut UdsClient<T>, family: &Family) -> Result<(), String> {
    let key = family.key().map_err(|e| e.to_string())?;
    client.session_control(family.session).map_err(|e| {
        format!(
            "the programming session {:02X} was refused: {}",
            family.session,
            uds_text(&e)
        )
    })?;
    client
        .security_access(family.security_level, key)
        .map_err(|e| format!("security access was refused: {}", uds_text(&e)))?;
    Ok(())
}

fn read_memory<T: Transport>(
    client: &mut UdsClient<T>,
    family: &Family,
    progress: &mut dyn FnMut(Step),
    stage: Stage,
) -> Result<Vec<u8>, String> {
    let total = family.size as usize;
    let chunk = usize::from(family.block);
    let mut image = Vec::with_capacity(total);
    while image.len() < total {
        let take = chunk.min(total - image.len());
        let address = family.start + image.len() as u32;
        let mut req = vec![SID_READ_MEMORY, 0x24];
        req.extend_from_slice(&address.to_be_bytes());
        req.extend_from_slice(&(take as u16).to_be_bytes());
        let mut last = String::new();
        let mut got = None;
        for _ in 0..BLOCK_TRIES {
            match client.request(&req) {
                Ok(body) => {
                    got = Some(body);
                    break;
                }
                Err(e @ UdsError::NoResponse { .. }) => last = uds_text(&e),
                Err(e) => return Err(format!("reading {address:08X}: {}", uds_text(&e))),
            }
        }
        let body = got.ok_or_else(|| format!("reading {address:08X}: {last}"))?;
        if body.len() != take {
            return Err(format!(
                "reading {address:08X} answered {} bytes, {take} were asked",
                body.len()
            ));
        }
        image.extend_from_slice(&body);
        progress(Step {
            stage,
            done: image.len(),
            total,
        });
    }
    Ok(image)
}

pub fn read_ecu<T: Transport>(
    client: &mut UdsClient<T>,
    family: &Family,
    progress: &mut dyn FnMut(Step),
) -> Result<EcuRead, String> {
    progress(Step {
        stage: Stage::Identity,
        done: 0,
        total: 1,
    });
    let identity = read_identity(client, family)?;
    progress(Step {
        stage: Stage::Unlock,
        done: 0,
        total: 1,
    });
    unlock(client, family)?;
    let image = read_memory(client, family, progress, Stage::Read)?;
    let _ = client.session_control(0x01);
    let record = ReadRecord {
        family: family.family.clone(),
        ecu: client.target().to_string(),
        start: family.start,
        size: image.len(),
        identity_sha256: identity_hash(&identity),
        identity: identity.clone(),
        sha256: sha256(&image),
    };
    Ok(EcuRead {
        identity,
        image,
        record,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Tune(Box<TuneSource>),
    Restore,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TuneSource {
    pub record: TuneRecord,
    pub definition: Definition,
    pub limits: LimitSet,
}

impl Source {
    pub fn tune(record: TuneRecord, definition: Definition, limits: LimitSet) -> Source {
        Source::Tune(Box::new(TuneSource {
            record,
            definition,
            limits,
        }))
    }
}

pub struct FlashJob<'a> {
    pub family: &'a Family,
    pub store: &'a BackupStore,
    pub store_root: &'a Path,
    pub image: &'a [u8],
    pub source: Source,
    pub battery: Option<BatteryRange>,
    pub cancel: Cancel,
}

pub struct Flasher<'a, T: Transport> {
    pub client: &'a mut UdsClient<T>,
    pub battery: Battery<T>,
    pub gate: &'a mut Gate,
}

enum Fail {
    Refused(Refused),
    NotDone(Stage, String),
}

fn reply_hex(sid: u8, body: &[u8]) -> String {
    let mut p = vec![sid | 0x40];
    p.extend_from_slice(body);
    hex(&p)
}

impl<T: Transport> Flasher<'_, T> {
    fn send(&mut self, req: &[u8]) -> Result<Vec<u8>, UdsError> {
        self.client.request_write(req)
    }

    fn routine(&mut self, id: u16, data: &[u8]) -> Result<Vec<u8>, UdsError> {
        let r = id.to_be_bytes();
        let mut req = vec![SID_ROUTINE, 0x01, r[0], r[1]];
        req.extend_from_slice(data);
        self.send(&req)
    }

    fn probe(&mut self, was: u8) -> (bool, bool) {
        for _ in 0..PROBE_TRIES {
            if let Ok(v) = self.client.read_did(uds::DID_ACTIVE_SESSION) {
                return (true, v.first().is_some_and(|s| *s != was));
            }
        }
        (false, false)
    }

    pub fn write(
        &mut self,
        allow: Option<&Allow>,
        job: FlashJob<'_>,
        progress: &mut dyn FnMut(Step),
    ) -> FlashReport {
        let function = job.family.function();
        let ecu = self.client.target();
        let mut report = FlashReport::new(ecu, function.clone());
        let mut erased = false;
        let result = self.run(allow, &job, &function, &mut report, &mut erased, progress);
        report.outcome = match result {
            Ok(sha) => FlashOutcome::Done { sha256: sha },
            Err(Fail::Refused(r)) => FlashOutcome::Refused(r),
            Err(Fail::NotDone(stage, why)) => {
                let (answering, restarted) = if erased {
                    self.probe(job.family.session)
                } else {
                    (true, false)
                };
                let backup = report
                    .identity
                    .as_ref()
                    .map(|id| backup_dir(job.store_root, id));
                FlashOutcome::NotDone {
                    stage,
                    why,
                    recovery: Recovery {
                        erased,
                        restarted,
                        answering,
                        options: vec![RecoveryOption::Retry, RecoveryOption::Restore],
                        backup,
                    },
                }
            }
        };
        report
    }

    fn checks(
        &mut self,
        job: &FlashJob<'_>,
        report: &mut FlashReport,
        identity: &EcuIdentity,
    ) -> Result<(), Fail> {
        let family = job.family;
        if job.image.len() != family.size as usize {
            return Err(Fail::Refused(Refused::Image(format!(
                "the image has {} bytes, the {} flash area holds {}",
                job.image.len(),
                family.family,
                family.size
            ))));
        }
        let (backup, stock) = job
            .store
            .load(identity)
            .map_err(|e| Fail::Refused(Refused::calib(e)))?;
        match &job.source {
            Source::Tune(t) => {
                calib::check_flash(
                    &t.definition,
                    &t.limits,
                    job.store,
                    identity,
                    &t.record,
                    job.image,
                )
                .map_err(|e| Fail::Refused(Refused::calib(e)))?;
                report.notes.push(format!(
                    "the tune was made from the stock image {}",
                    backup.sha256
                ));
            }
            Source::Restore => {
                if job.image != stock.as_slice() {
                    return Err(Fail::Refused(Refused::Image(
                        "a restore writes only the stock image kept for this control unit".into(),
                    )));
                }
            }
        }
        calib::checksum::verify(&family.definition(), job.image)
            .map_err(|e| Fail::Refused(Refused::calib(e)))?;
        Ok(())
    }

    fn run(
        &mut self,
        allow: Option<&Allow>,
        job: &FlashJob<'_>,
        function: &Function,
        report: &mut FlashReport,
        erased: &mut bool,
        progress: &mut dyn FnMut(Step),
    ) -> Result<String, Fail> {
        let family = job.family;
        let ecu = self.client.target();
        self.gate
            .precheck(ecu, allow, function)
            .map_err(|r| Fail::Refused(Refused::Gate(r)))?;
        let Some(range) = job.battery else {
            return Err(Fail::Refused(Refused::Gate(Refusal::BatteryNotSet)));
        };
        family.key().map_err(Fail::Refused)?;
        progress(Step {
            stage: Stage::Identity,
            done: 0,
            total: 1,
        });
        let identity =
            read_identity(self.client, family).map_err(|e| Fail::Refused(Refused::Identity(e)))?;
        report.identity = Some(identity.clone());
        progress(Step {
            stage: Stage::Checks,
            done: 0,
            total: 1,
        });
        self.checks(job, report, &identity)?;
        if job.cancel.requested() {
            return Err(Fail::Refused(Refused::Cancelled));
        }
        progress(Step {
            stage: Stage::Unlock,
            done: 0,
            total: 1,
        });
        unlock(self.client, family).map_err(|e| Fail::NotDone(Stage::Unlock, e))?;
        let previous = self.gate.battery();
        self.gate.set_battery(range);
        let admitted = {
            let mut target = UdsTarget::new(self.client, self.battery);
            self.gate.admit(&mut target, allow, function)
        };
        self.gate.set_battery(previous);
        report.battery = admitted.battery;
        report.session = admitted.session;
        if let Err(r) = admitted.result {
            let _ = self.client.session_control(0x01);
            return Err(Fail::Refused(Refused::Gate(r)));
        }
        if !job.cancel.lock() {
            let _ = self.client.session_control(0x01);
            return Err(Fail::Refused(Refused::Cancelled));
        }
        progress(Step {
            stage: Stage::Erase,
            done: 0,
            total: 1,
        });
        *erased = true;
        let body = self
            .routine(
                family.erase_routine,
                &family.alfid(family.start, family.size),
            )
            .map_err(|e| {
                if e.nrc().is_some() {
                    *erased = false;
                }
                Fail::NotDone(Stage::Erase, uds_text(&e))
            })?;
        let echo = family.erase_routine.to_be_bytes();
        if !body.starts_with(&[0x01, echo[0], echo[1]]) || body.get(3).is_some_and(|s| *s != 0) {
            return Err(Fail::NotDone(
                Stage::Erase,
                format!(
                    "the erase answered {}, not a finished erase",
                    reply_hex(SID_ROUTINE, &body)
                ),
            ));
        }
        report
            .confirmed
            .push(format!("erase: {}", reply_hex(SID_ROUTINE, &body)));
        self.transfer(job, function, report, progress)?;
        progress(Step {
            stage: Stage::Check,
            done: 0,
            total: 1,
        });
        let body = self
            .routine(family.check_routine, &[])
            .map_err(|e| Fail::NotDone(Stage::Check, uds_text(&e)))?;
        let echo = family.check_routine.to_be_bytes();
        if !body.starts_with(&[0x01, echo[0], echo[1]]) {
            return Err(Fail::NotDone(
                Stage::Check,
                format!(
                    "the check routine answered {}",
                    reply_hex(SID_ROUTINE, &body)
                ),
            ));
        }
        if body.get(3).is_some_and(|s| *s != 0) {
            return Err(Fail::NotDone(
                Stage::Check,
                format!(
                    "the control unit's check routine reports the memory does not verify (result {:02X})",
                    body[3]
                ),
            ));
        }
        report
            .confirmed
            .push(format!("check routine: {}", reply_hex(SID_ROUTINE, &body)));
        let back = read_memory(self.client, family, progress, Stage::ReadBack)
            .map_err(|e| Fail::NotDone(Stage::ReadBack, e))?;
        if let Some(at) = back.iter().zip(job.image).position(|(a, b)| a != b) {
            log::error!(
                "read back of {} differs from the image at {:08X}: the control unit holds {:02X}, the image {:02X}",
                ecu,
                family.start + at as u32,
                back[at],
                job.image[at]
            );
            return Err(Fail::NotDone(
                Stage::ReadBack,
                format!(
                    "the read back differs from the image at {:08X}: the control unit holds {:02X}, the image {:02X}",
                    family.start + at as u32,
                    back[at],
                    job.image[at]
                ),
            ));
        }
        log::info!(
            "read back of {} matches the image: {} bytes, sha256 {}",
            ecu,
            back.len(),
            sha256(&back)
        );
        report.confirmed.push(format!(
            "read back: {} bytes match, sha256 {}",
            back.len(),
            sha256(&back)
        ));
        progress(Step {
            stage: Stage::Reset,
            done: 0,
            total: 1,
        });
        match self.send(&[SID_RESET, 0x01]) {
            Ok(body) => report
                .confirmed
                .push(format!("reset: {}", reply_hex(SID_RESET, &body))),
            Err(e) => report.notes.push(format!(
                "the reset after the write was not confirmed ({}); switch the ignition off and on",
                uds_text(&e)
            )),
        }
        Ok(sha256(&back))
    }

    fn transfer(
        &mut self,
        job: &FlashJob<'_>,
        function: &Function,
        report: &mut FlashReport,
        progress: &mut dyn FnMut(Step),
    ) -> Result<(), Fail> {
        let family = job.family;
        let total = job.image.len();
        progress(Step {
            stage: Stage::Transfer,
            done: 0,
            total,
        });
        let body = self
            .send(&function.request())
            .map_err(|e| Fail::NotDone(Stage::Transfer, uds_text(&e)))?;
        let max = match body.as_slice() {
            [lfi, rest @ ..] if usize::from(lfi >> 4) == rest.len() && !rest.is_empty() => {
                rest.iter().fold(0usize, |a, b| a << 8 | usize::from(*b))
            }
            _ => {
                return Err(Fail::NotDone(
                    Stage::Transfer,
                    format!(
                        "the request download answered {}, with no block length",
                        reply_hex(0x34, &body)
                    ),
                ));
            }
        };
        report
            .confirmed
            .push(format!("request download: {}", reply_hex(0x34, &body)));
        let chunk = usize::from(family.block).min(max.saturating_sub(2)).max(1);
        let mut seq: u8 = 1;
        let mut sent = 0usize;
        for (n, data) in job.image.chunks(chunk).enumerate() {
            let mut req = vec![SID_TRANSFER_DATA, seq];
            req.extend_from_slice(data);
            let mut tries = 0;
            loop {
                tries += 1;
                match self.send(&req) {
                    Ok(body) if body.first() == Some(&seq) => break,
                    Ok(body) => {
                        return Err(Fail::NotDone(
                            Stage::Transfer,
                            format!(
                                "block {} answered {}, not its sequence {seq:02X}",
                                n + 1,
                                reply_hex(SID_TRANSFER_DATA, &body)
                            ),
                        ));
                    }
                    Err(UdsError::NoResponse { .. }) if tries < BLOCK_TRIES => {
                        report.notes.push(format!(
                            "block {} at {:08X} got no answer and was sent again",
                            n + 1,
                            family.start + sent as u32
                        ));
                    }
                    Err(e) => {
                        return Err(Fail::NotDone(
                            Stage::Transfer,
                            format!(
                                "block {} at {:08X} ({} of {total} bytes sent): {}",
                                n + 1,
                                family.start + sent as u32,
                                sent,
                                uds_text(&e)
                            ),
                        ));
                    }
                }
            }
            sent += data.len();
            seq = seq.wrapping_add(1);
            progress(Step {
                stage: Stage::Transfer,
                done: sent,
                total,
            });
        }
        report.confirmed.push(format!(
            "transfer data: {} blocks confirmed",
            total.div_ceil(chunk)
        ));
        let body = self
            .send(&[SID_TRANSFER_EXIT])
            .map_err(|e| Fail::NotDone(Stage::Transfer, uds_text(&e)))?;
        report.confirmed.push(format!(
            "transfer exit: {}",
            reply_hex(SID_TRANSFER_EXIT, &body)
        ));
        Ok(())
    }
}

pub fn flash_status(verified: &crate::Verified, family: &Family, ecu: Option<CanId>) -> String {
    let car = crate::VerifiedCar {
        ecu,
        family: Some(&family.family),
        ..crate::VerifiedCar::default()
    };
    verified.status(crate::function::UDS_FLASH, &car)
}

pub fn answers_from(ecu: CanId) -> CanId {
    response_id(ecu).unwrap_or(ecu)
}
