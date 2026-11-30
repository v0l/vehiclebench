use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use clap::Args;
use modules::{Options, Probe, Scan, ScanProfile, Sheet, Sort};

use crate::Out;

#[derive(Args, Clone, Debug)]
pub struct ModulesArgs {
    #[arg(long, help = "print the scan as JSON")]
    pub json: bool,
    #[arg(long, help = "print a text map of the buses and the modules on them")]
    pub map: bool,
    #[arg(
        long,
        value_name = "PROFILE",
        help = "scan profile: a shipped id (generic-11bit, generic-29bit, two-bus-example, workshop-example) or a TOML file. Without it a shipped profile is picked by VIN or by simulator network"
    )]
    pub profile: Option<String>,
    #[arg(long, help = "do not use any scan profile")]
    pub no_profile: bool,
    #[arg(long, help = "sort by fault count instead of address")]
    pub by_faults: bool,
    #[arg(
        long,
        default_value_t = 100,
        help = "milliseconds to wait at each swept address"
    )]
    pub wait_ms: u64,
    #[arg(long, help = "skip the 29 bit sweep of 18DA00F1 to 18DAFFF1")]
    pub no_sweep_29: bool,
    #[arg(long, value_name = "FILE", help = "also save the list as CSV")]
    pub csv: Option<PathBuf>,
    #[arg(
        long,
        value_name = "FILE",
        help = "also save a job sheet report (Markdown) with the VIN, date and adapter"
    )]
    pub report: Option<PathBuf>,
}

pub fn pick_profile(
    args: &ModulesArgs,
    network: Option<&str>,
    vin: Option<&str>,
) -> Result<Option<ScanProfile>, String> {
    if args.no_profile {
        return Ok(None);
    }
    if let Some(p) = &args.profile {
        return modules::resolve(p).map(Some).map_err(|e| e.to_string());
    }
    Ok(network
        .and_then(modules::by_network)
        .or_else(|| vin.and_then(modules::by_vin)))
}

pub fn run(
    probe: &mut dyn Probe,
    args: &ModulesArgs,
    profile: Option<&ScanProfile>,
    adapter: &str,
    out: &mut Out,
) -> Result<bool, String> {
    let opts = Options {
        wait: Duration::from_millis(args.wait_ms.max(10)),
        sweep_29: !args.no_sweep_29,
        ..Options::default()
    };
    let cancel = AtomicBool::new(false);
    let quiet = args.json;
    let mut last = String::new();
    let scan = modules::discover(probe, profile, opts, &cancel, &mut |p| {
        if quiet {
            return;
        }
        let line = format!("{}: {}", p.stage.label(), p.at);
        if line != last {
            eprintln!("scan {}", p.line());
            last = line;
        }
    });
    print(&scan, args, out);
    save(&scan, args, adapter)?;
    Ok(scan.answered() > 0)
}

fn print(scan: &Scan, args: &ModulesArgs, out: &mut Out) {
    if args.json {
        println!("{}", modules::json(scan));
        return;
    }
    if let Some(p) = &scan.profile {
        say!(out, "scan profile: {p}");
    }
    if let Some(v) = &scan.vin {
        say!(out, "VIN: {v}");
    }
    let sort = if args.by_faults {
        Sort::Faults
    } else {
        Sort::Address
    };
    if args.map {
        let _ = std::io::Write::write_all(out.w, modules::text_map(scan).as_bytes());
    } else {
        let _ = std::io::Write::write_all(out.w, modules::table(scan, sort).as_bytes());
    }
    say!(out, "{}", modules::summary(scan));
    for n in &scan.notes {
        say!(out, "note: {n}");
    }
}

fn save(scan: &Scan, args: &ModulesArgs, adapter: &str) -> Result<(), String> {
    if let Some(path) = &args.csv {
        std::fs::write(path, modules::csv(scan))
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        eprintln!("saved {}", path.display());
    }
    if let Some(path) = &args.report {
        let sheet = Sheet {
            scan,
            date: modules::utc_stamp(SystemTime::now()),
            adapter: adapter.to_string(),
        };
        std::fs::write(path, modules::report(&sheet))
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        eprintln!("saved {}", path.display());
    }
    Ok(())
}
