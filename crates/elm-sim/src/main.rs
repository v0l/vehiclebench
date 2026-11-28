use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use clap::Parser;
use elm_sim::{
    BUS_NAMES, Car, PROFILE_NAMES, Profile, Replay, bus_by_name, serve_replay_listener, serve_tcp,
};

#[derive(Parser)]
#[command(
    name = "elm-sim",
    about = "ELM327 simulator with a scripted OBD-II and UDS car, served over TCP"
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
    #[arg(
        long,
        default_value = "can11",
        help = "can11, can29, iso9141, kwp-5baud, kwp-fast or none"
    )]
    bus: String,
    #[arg(long, help = "let mode 04 and UDS service 14 clear the codes")]
    allow_clear: bool,
    #[arg(
        long,
        help = "play back a recorded session (a tests/fixtures/*.log file) instead of the scripted car"
    )]
    replay: Option<std::path::PathBuf>,
    #[arg(
        long,
        help = "make engine speed, speed, load and throttle change on every read"
    )]
    moving: bool,
}

fn main() -> std::process::ExitCode {
    let args = Args::parse();
    if let Some(path) = &args.replay {
        let replay = match Replay::load(path) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("elm-sim: {e}");
                return std::process::ExitCode::from(2);
            }
        };
        let listener = match TcpListener::bind(&args.listen) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("elm-sim: {e}");
                return std::process::ExitCode::FAILURE;
            }
        };
        eprintln!(
            "elm-sim: replaying {} ({} commands) at {}",
            path.display(),
            replay.entries.len(),
            args.listen
        );
        return match serve_replay_listener(listener, replay, false) {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("elm-sim: {e}");
                std::process::ExitCode::FAILURE
            }
        };
    }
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
            "unknown bus {:?}, pick one of {}",
            args.bus,
            BUS_NAMES.join(", ")
        );
        return std::process::ExitCode::from(2);
    };
    let mut car = Car {
        bus,
        allow_clear: args.allow_clear,
        moving: args.moving,
        ..Car::default()
    };
    if let Some(uds) = car.uds.as_mut() {
        uds.allow_clear = args.allow_clear;
    }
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
