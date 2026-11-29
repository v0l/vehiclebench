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
    #[arg(
        long,
        help = "serve a CAN network from a file such as data/sim/petrol.toml, or a shipped name (petrol, ev, car29), instead of the built in car"
    )]
    network: Option<String>,
    #[arg(
        long,
        requires = "network",
        help = "take control commands (set, dtc, offline, online, load) on this TCP address, such as 127.0.0.1:35001"
    )]
    control: Option<String>,
    #[arg(
        long,
        requires = "network",
        help = "bridge the network onto a SocketCAN interface such as vcan0 (needs a build with --features socketcan)"
    )]
    socketcan: Option<String>,
}

fn run_network(args: &Args, profile: Profile, spec: &str) -> std::process::ExitCode {
    let file = match can_net_sim::shipped::resolve(spec) {
        Ok(f) => f,
        Err(errors) => {
            for e in errors {
                eprintln!("elm-sim: {spec}: {e}");
            }
            return std::process::ExitCode::from(2);
        }
    };
    let name = file.network.name.clone();
    let runner = can_net_sim::Runner::start(can_net_sim::Network::new(file));
    if let Some(addr) = &args.control {
        match TcpListener::bind(addr) {
            Ok(l) => {
                can_net_sim::control::serve(l, runner.clone());
                eprintln!("elm-sim: control commands at {addr}");
            }
            Err(e) => {
                eprintln!("elm-sim: control {addr}: {e}");
                return std::process::ExitCode::FAILURE;
            }
        }
    }
    let _bridge = match bridge(&runner, args.socketcan.as_deref()) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("elm-sim: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let modules = runner.with(|n| n.names().join(", "));
    eprintln!(
        "elm-sim: profile {} on network {name} ({modules}) listening at {}",
        profile.name, args.listen
    );
    let listener = match TcpListener::bind(&args.listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("elm-sim: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let port = runner.port("elm-sim");
        let car = Arc::new(Mutex::new(Car::on_network(port)));
        let profile = profile.clone();
        std::thread::spawn(move || {
            let peer = stream
                .peer_addr()
                .map(|a| a.to_string())
                .unwrap_or_default();
            let link = elm_sim::tcp_link(stream, &peer);
            elm_sim::serve(link, profile, car);
        });
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(all(feature = "socketcan", target_os = "linux"))]
fn bridge(
    runner: &can_net_sim::Runner,
    interface: Option<&str>,
) -> Result<Option<can_net_sim::vcan::Bridge>, String> {
    match interface {
        None => Ok(None),
        Some(i) => can_net_sim::vcan::Bridge::open(runner, i)
            .map(Some)
            .map_err(|e| e.to_string()),
    }
}

#[cfg(not(all(feature = "socketcan", target_os = "linux")))]
fn bridge(_runner: &can_net_sim::Runner, interface: Option<&str>) -> Result<Option<()>, String> {
    match interface {
        None => Ok(None),
        Some(i) => Err(format!(
            "--socketcan {i}: this build has no SocketCAN; rebuild with --features socketcan"
        )),
    }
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
    if let Some(spec) = &args.network {
        return run_network(&args, profile, spec);
    }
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
