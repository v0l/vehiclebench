use std::path::{Path, PathBuf};

use calib::{BackupStore, EcuIdentity, LimitSet, TuneRecord};
use clap::{Args, Subcommand};
use isotp::Transport;
use uds::UdsClient;
use writes::{
    BatteryRange, Cancel, Family, FlashJob, FlashOutcome, FlashReport, Flasher, Gate, Refusal,
    Source, Stage, Step, Verified, flash_status, read_ecu, save_read,
};

use crate::Out;

#[derive(Args, Clone, Debug)]
pub struct EcuArgs {
    #[arg(
        long,
        default_value = "7E0",
        value_parser = crate::uds_cmd::parse_can_id,
        help = "the control unit to read or flash, such as 7E0"
    )]
    pub ecu: isotp::CanId,
    #[arg(
        long,
        default_value = "simflash",
        help = "the flash family, which gives the memory layout and the security level (shipped: simflash, the simulator's)"
    )]
    pub family: String,
    #[arg(
        long,
        value_name = "DIR",
        help = "where stock backups are kept, default the vehiclebench data folder"
    )]
    pub backups: Option<PathBuf>,
    #[arg(
        long,
        default_value_t = 1000,
        help = "milliseconds to wait for an answer (P2)"
    )]
    pub p2_ms: u64,
    #[command(subcommand)]
    pub command: EcuCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum EcuCommand {
    #[command(
        about = "read the whole calibration area to a file, with the identity beside it, and keep it as the stock backup. Read only"
    )]
    Read {
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
    },
    #[command(
        about = "flash a saved tune. A write: refused unless --confirm names this ECU, the stock backup is on disk, the checksums verify and the battery is inside --min-volts and --max-volts"
    )]
    Write {
        #[arg(long, value_name = "FILE", help = "the tune image (.bin)")]
        tune: PathBuf,
        #[arg(
            long,
            value_name = "FILE",
            help = "the tune record saved with it, default FILE.toml beside the image"
        )]
        record: Option<PathBuf>,
        #[arg(
            long,
            value_name = "FILE",
            help = "the calibration definition the tune was made with, default the family's shipped one"
        )]
        definition: Option<PathBuf>,
        #[arg(long, value_name = "DIR", help = "a folder of your own limit files")]
        limits: Option<PathBuf>,
        #[command(flatten)]
        gate: WriteGate,
    },
    #[command(
        about = "make a tune file from the stock backup of this control unit: set parameters of the calibration definition, check them against the limits, fix the checksums, and save the image and its record. Nothing is sent to the car"
    )]
    Tune {
        #[arg(
            long,
            value_name = "FILE",
            help = "where to save the tune image; its record goes to FILE.toml"
        )]
        out: PathBuf,
        #[arg(
            long = "set",
            value_name = "NAME=VALUE",
            required = true,
            help = "a parameter to change, repeatable, such as \"Idle target=900\""
        )]
        set: Vec<String>,
        #[arg(
            long,
            value_name = "PHRASE",
            help = "a typed confirmation the limits ask for, repeatable"
        )]
        allow: Vec<String>,
        #[arg(
            long,
            value_name = "FILE",
            help = "the calibration definition, default the family's shipped one"
        )]
        definition: Option<PathBuf>,
        #[arg(long, value_name = "DIR", help = "a folder of your own limit files")]
        limits: Option<PathBuf>,
    },
    #[command(
        about = "write the stock backup of this ECU back to it, the way out of a failed flash. A write, gated like ecu write"
    )]
    Restore {
        #[command(flatten)]
        gate: WriteGate,
    },
}

#[derive(Args, Clone, Debug)]
pub struct WriteGate {
    #[arg(
        long,
        value_parser = crate::uds_cmd::parse_can_id,
        help = "type the CAN id (--ecu) of the control unit to flash, to confirm the write"
    )]
    pub confirm: Option<isotp::CanId>,
    #[arg(
        long,
        help = "the lowest battery voltage you accept for a flash; there is no default, set it for your charger"
    )]
    pub min_volts: Option<f32>,
    #[arg(
        long,
        help = "the highest battery voltage you accept for a flash; without it there is no upper limit"
    )]
    pub max_volts: Option<f32>,
}

impl WriteGate {
    fn range(&self) -> Option<BatteryRange> {
        self.min_volts.map(|min| BatteryRange {
            min,
            max: self.max_volts.unwrap_or(f32::INFINITY),
        })
    }
}

pub fn uds_args(args: &EcuArgs) -> crate::uds_cmd::UdsArgs {
    crate::uds_cmd::UdsArgs {
        tx: Some(args.ecu),
        rx: None,
        p2_ms: args.p2_ms,
        command: crate::uds_cmd::UdsCommand::Ecu(Box::new(args.clone())),
    }
}

pub fn default_backups() -> PathBuf {
    if let Some(dir) = std::env::var_os("VEHICLEBENCH_BACKUPS") {
        return PathBuf::from(dir);
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA")
    } else {
        std::env::var_os("HOME")
    }
    .or_else(|| std::env::var_os("USERPROFILE"))
    .map(PathBuf::from)
    .unwrap_or_else(std::env::temp_dir);
    base.join("vehiclebench").join("backups")
}

fn progress_printer<'a, 'b>(out: &'a mut Out<'b>) -> impl FnMut(Step) + 'a {
    let mut last: Option<(Stage, usize)> = None;
    move |s: Step| {
        let quarter = if s.total > 1 { s.done * 4 / s.total } else { 0 };
        if last == Some((s.stage, quarter)) {
            return;
        }
        last = Some((s.stage, quarter));
        if s.total > 1 {
            say!(out, "  {}: {} of {} bytes", s.stage.name(), s.done, s.total);
        } else {
            say!(out, "  {}", s.stage.name());
        }
    }
}

fn definition_and_limits(
    family: &Family,
    definition: Option<&Path>,
    limits: Option<&Path>,
) -> Result<(calib::Definition, LimitSet), String> {
    let def = match definition {
        Some(p) => {
            let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
            calib::import(&bytes).map_err(|e| e.to_string())?.definition
        }
        None => family.calibration().ok_or_else(|| {
            format!(
                "no calibration definition is shipped for {}; give it with --definition",
                family.family
            )
        })?,
    };
    let mut set = LimitSet::builtin();
    if let Some(dir) = limits {
        set.load_dir(dir).map_err(|e| e.to_string())?;
    }
    Ok((def, set))
}

fn load_tune(
    family: &Family,
    tune: &Path,
    record: Option<&Path>,
    definition: Option<&Path>,
    limits: Option<&Path>,
) -> Result<(Vec<u8>, Source), String> {
    let image = std::fs::read(tune).map_err(|e| format!("{}: {e}", tune.display()))?;
    let record_path = record
        .map(Path::to_path_buf)
        .unwrap_or_else(|| writes::record_path(tune));
    let text = std::fs::read_to_string(&record_path).map_err(|e| {
        format!(
            "{}: {e}. A tune is flashed only with the record saved with it",
            record_path.display()
        )
    })?;
    let record = TuneRecord::from_toml(&text).map_err(|e| e.to_string())?;
    let (def, set) = definition_and_limits(family, definition, limits)?;
    Ok((image, Source::tune(record, def, set)))
}

fn stock_of(store_root: &Path, identity: &EcuIdentity) -> Result<Vec<u8>, String> {
    BackupStore::new(store_root)
        .load(identity)
        .map(|(_, image)| image)
        .map_err(|e| e.to_string())
}

fn print_report(out: &mut Out<'_>, r: &FlashReport) {
    if let Some(id) = &r.identity {
        say!(
            out,
            "  identity: hardware {} software {} VIN {}",
            id.hardware,
            id.software,
            id.vin
        );
    }
    if let Some(v) = r.battery {
        say!(out, "  battery: {v:.1} V");
    }
    if let Some(s) = r.session {
        say!(out, "  session: {s:02X} ({})", uds::session_name(s));
    }
    for c in &r.confirmed {
        say!(out, "  confirmed {c}");
    }
    for n in &r.notes {
        say!(out, "  note: {n}");
    }
}

pub fn run<T: Transport>(
    client: &mut UdsClient<T>,
    args: &EcuArgs,
    battery: writes::Battery<T>,
    out: &mut Out,
) -> Result<bool, String> {
    let family = Family::by_name(&args.family).ok_or_else(|| {
        let known: Vec<String> = Family::shipped().into_iter().map(|f| f.family).collect();
        format!(
            "no flash family {:?}; the shipped ones are {}",
            args.family,
            known.join(", ")
        )
    })?;
    let store_root = args.backups.clone().unwrap_or_else(default_backups);
    match &args.command {
        EcuCommand::Read { out: file } => {
            say!(
                out,
                "read: {} bytes at {:08X} of a {} control unit on {}",
                family.size,
                family.start,
                family.family,
                client.target()
            );
            let read = {
                let mut p = progress_printer(out);
                read_ecu(client, &family, &mut p)?
            };
            let saved = save_read(&read, file, &store_root)?;
            say!(
                out,
                "identity: hardware {} software {} VIN {} (sha256 {})",
                read.identity.hardware,
                read.identity.software,
                read.identity.vin,
                read.record.identity_sha256
            );
            say!(
                out,
                "image: {} ({} bytes, sha256 {})",
                saved.image.display(),
                read.image.len(),
                read.record.sha256
            );
            say!(out, "record: {}", saved.record.display());
            match &saved.backup {
                writes::BackupNote::Kept(d) => {
                    say!(out, "stock backup: kept in {}", d.display())
                }
                writes::BackupNote::AlreadyKept(d) => {
                    say!(
                        out,
                        "stock backup: the same image is already kept in {}",
                        d.display()
                    )
                }
                writes::BackupNote::Different(e) => {
                    say!(out, "stock backup: not replaced: {e}")
                }
            }
            Ok(true)
        }
        EcuCommand::Write {
            tune,
            record,
            definition,
            limits,
            gate,
        } => {
            let (image, source) = load_tune(
                &family,
                tune,
                record.as_deref(),
                definition.as_deref(),
                limits.as_deref(),
            )?;
            flash(
                client,
                &family,
                &store_root,
                &image,
                source,
                gate,
                battery,
                out,
            )
        }
        EcuCommand::Tune {
            out: file,
            set,
            allow,
            definition,
            limits,
        } => {
            let identity = writes::read_identity(client, &family)?;
            let (def, limit_set) =
                definition_and_limits(&family, definition.as_deref(), limits.as_deref())?;
            let store = BackupStore::new(&store_root);
            let (backup, stock) = store.load(&identity).map_err(|e| e.to_string())?;
            let mut image = stock.clone();
            for pair in set {
                let (name, value) = pair
                    .split_once('=')
                    .ok_or_else(|| format!("{pair:?} is not NAME=VALUE"))?;
                let values: Vec<f64> = value
                    .split(',')
                    .map(|v| {
                        v.trim()
                            .parse::<f64>()
                            .map_err(|_| format!("{v:?} is not a number"))
                    })
                    .collect::<Result<_, _>>()?;
                calib::write(&def, &mut image, name.trim(), &values).map_err(|e| e.to_string())?;
            }
            let record = calib::save_tune(&def, &limit_set, &backup, &stock, &mut image, allow)
                .map_err(|e| e.to_string())?;
            if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(file, &image).map_err(|e| format!("{}: {e}", file.display()))?;
            let rec = writes::record_path(file);
            std::fs::write(&rec, record.to_toml().map_err(|e| e.to_string())?)
                .map_err(|e| format!("{}: {e}", rec.display()))?;
            for c in &record.changes {
                for cell in &c.cells {
                    say!(
                        out,
                        "  {} cell {}: {} to {}",
                        c.parameter,
                        cell.index,
                        cell.stock,
                        cell.new
                    );
                }
            }
            say!(
                out,
                "tune: {} (sha256 {})",
                file.display(),
                record.image_sha256
            );
            say!(out, "record: {}", rec.display());
            say!(out, "based on the stock image {}", record.base_sha256);
            Ok(true)
        }
        EcuCommand::Restore { gate } => {
            let identity = writes::read_identity(client, &family)?;
            let image = stock_of(&store_root, &identity)?;
            say!(
                out,
                "restore: the stock image of hardware {} software {} VIN {} ({})",
                identity.hardware,
                identity.software,
                identity.vin,
                writes::backup_dir(&store_root, &identity).display()
            );
            flash(
                client,
                &family,
                &store_root,
                &image,
                Source::Restore,
                gate,
                battery,
                out,
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn flash<T: Transport>(
    client: &mut UdsClient<T>,
    family: &Family,
    store_root: &Path,
    image: &[u8],
    source: Source,
    gate_args: &WriteGate,
    battery: writes::Battery<T>,
    out: &mut Out,
) -> Result<bool, String> {
    let ecu = client.target();
    let function = family.function();
    say!(out, "write: {function} on control unit {ecu}");
    for lost in function.loses() {
        say!(out, "  lost: {lost}");
    }
    for kept in function.keeps() {
        say!(out, "  kept: {kept}");
    }
    say!(
        out,
        "  verified: {}",
        flash_status(&Verified::shipped(), family, Some(ecu))
    );
    let mut gate = Gate::on();
    let allow = match gate_args.confirm {
        None => None,
        Some(typed) => Some(
            gate.allow(ecu, &function, &typed.to_string())
                .map_err(|r| format!("not sent: {r}"))?,
        ),
    };
    let store = BackupStore::new(store_root);
    let report = {
        let mut flasher = Flasher {
            client,
            battery,
            gate: &mut gate,
        };
        let mut p = progress_printer(out);
        flasher.write(
            allow.as_ref(),
            FlashJob {
                family,
                store: &store,
                store_root,
                image,
                source,
                battery: gate_args.range(),
                cancel: Cancel::default(),
            },
            &mut p,
        )
    };
    print_report(out, &report);
    match &report.outcome {
        FlashOutcome::Refused(writes::Refused::Gate(Refusal::NoToken)) => Err(format!(
            "{}. Confirm it with --confirm {ecu}",
            report.text()
        )),
        FlashOutcome::Refused(writes::Refused::Gate(Refusal::BatteryNotSet)) => {
            Err(format!("{}. Give it with --min-volts", report.text()))
        }
        FlashOutcome::Refused(_) => Err(report.text()),
        FlashOutcome::NotDone { .. } => {
            say!(out, "{}", report.text());
            Ok(false)
        }
        FlashOutcome::Done { .. } => {
            say!(out, "{}", report.text());
            Ok(true)
        }
    }
}
