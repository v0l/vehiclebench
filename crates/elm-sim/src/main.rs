use std::sync::{Arc, Mutex};

use clap::Parser;
use elm_sim::{Car, PROFILE_NAMES, Profile, bus_by_name, serve_tcp};

#[derive(Parser)]
#[command(
    name = "elm-sim",
    about = "ELM327 simulator with a scripted OBD-II car, served over TCP"
)]
struct Args {
    #[arg(long, default_value = "127.0.0.1:35000")]
    listen: String,
    #[arg(
        long,
        default_value = "genuine",
        help = "genuine, clone, clone-v15, stn, slow or unknown"
    )]
    profile: String,
    #[arg(long, default_value = "can11", help = "can11, can29, iso9141 or none")]
    bus: String,
    #[arg(long, help = "let mode 04 clear the codes")]
    allow_clear: bool,
    #[arg(
        long,
        help = "make engine speed, speed, load and throttle change on every read"
    )]
    moving: bool,
}

fn main() -> std::process::ExitCode {
    let args = Args::parse();
    let Some(profile) = Profile::by_name(&args.profile) else {
        eprintln!(
            "unknown profile {:?}, pick one of {}",
            args.profile,
            PROFILE_NAMES.join(", ")
        );
        return std::process::ExitCode::from(2);
    };
    let Some(bus) = bus_by_name(&args.bus) else {
        eprintln!(
            "unknown bus {:?}, pick can11, can29, iso9141 or none",
            args.bus
        );
        return std::process::ExitCode::from(2);
    };
    let car = Car {
        bus,
        allow_clear: args.allow_clear,
        moving: args.moving,
        ..Car::default()
    };
    eprintln!(
        "elm-sim: profile {} on {} listening at {}",
        profile.name, args.bus, args.listen
    );
    match serve_tcp(&args.listen, profile, Arc::new(Mutex::new(car)), false) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("elm-sim: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
