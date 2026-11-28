use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};

use crate::network::Network;
use crate::realtime::Runner;
use crate::wire::MS;

pub const HELP: &str = "commands: modules | set MODULE SIGNAL VALUE | release MODULE SIGNAL | dtc add MODULE CODE [STATUS] | dtc clear MODULE [CODE] | offline MODULE | online MODULE | load [BUS] | time | help | quit";

fn number(t: &str) -> Option<f64> {
    t.parse().ok()
}

fn byte(t: &str) -> Option<u8> {
    let t = t.trim_start_matches("0x");
    u8::from_str_radix(t, 16).ok()
}

pub fn execute(net: &mut Network, line: &str) -> Result<String, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        [] => Ok(String::new()),
        ["help"] => Ok(HELP.into()),
        ["modules"] => Ok(net
            .info()
            .iter()
            .map(|m| {
                format!(
                    "{} {} {} {} {} {} dtcs={} session={:02X}",
                    m.name,
                    m.kind,
                    m.bus,
                    m.request,
                    m.response,
                    if m.online { "online" } else { "offline" },
                    m.dtcs,
                    m.session
                )
            })
            .collect::<Vec<_>>()
            .join("\n")),
        ["set", module, signal, value] => {
            let v = number(value).ok_or_else(|| format!("{value:?} is not a number"))?;
            net.set_signal(module, signal, Some(v))?;
            Ok(format!("{module} {signal} = {v}"))
        }
        ["release", module, signal] => {
            net.set_signal(module, signal, None)?;
            Ok(format!("{module} {signal} follows its generator again"))
        }
        ["dtc", "add", module, code] => {
            net.add_dtc(module, code, 0x09)?;
            Ok(format!("{module} {code} status 09"))
        }
        ["dtc", "add", module, code, status] => {
            let s = byte(status).ok_or_else(|| format!("{status:?} is not a hex status byte"))?;
            net.add_dtc(module, code, s)?;
            Ok(format!("{module} {code} status {s:02X}"))
        }
        ["dtc", "clear", module] => {
            net.clear_dtc(module, None)?;
            Ok(format!("{module} codes cleared"))
        }
        ["dtc", "clear", module, code] => {
            net.clear_dtc(module, Some(code))?;
            Ok(format!("{module} {code} cleared"))
        }
        ["offline", module] => {
            net.set_online(module, false)?;
            Ok(format!("{module} offline"))
        }
        ["online", module] => {
            net.set_online(module, true)?;
            Ok(format!("{module} online"))
        }
        ["load"] => Ok(loads(net, None)),
        ["load", bus] => {
            if !net.sim.buses.iter().any(|b| b.name == *bus) {
                return Err(format!("no bus {bus:?}"));
            }
            Ok(loads(net, Some(bus)))
        }
        ["time"] => Ok(format!("{:.3} ms", net.now() as f64 / MS as f64)),
        _ => Err(format!("not understood: {line:?}. {HELP}")),
    }
}

fn loads(net: &Network, only: Option<&str>) -> String {
    net.sim
        .buses
        .iter()
        .enumerate()
        .filter(|(_, b)| only.is_none_or(|o| o == b.name))
        .map(|(i, b)| {
            format!(
                "{} {:.1}% frames={} errors={} dropped={}",
                b.name,
                net.sim.bus_load(i) * 100.0,
                b.frames,
                b.error_frames,
                b.dropped
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn answer(runner: &Runner, line: &str) -> String {
    match runner.with(|net| execute(net, line)) {
        Ok(t) if t.is_empty() => "ok".into(),
        Ok(t) => format!("ok {}", t.replace('\n', "\nok ")),
        Err(e) => format!("error {e}"),
    }
}

pub fn serve(listener: TcpListener, runner: Runner) -> JoinHandle<()> {
    thread::Builder::new()
        .name("can-net-control".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let runner = runner.clone();
                thread::spawn(move || {
                    let Ok(mut out) = stream.try_clone() else {
                        return;
                    };
                    for line in BufReader::new(stream).lines() {
                        let Ok(line) = line else { return };
                        if line.trim() == "quit" {
                            let _ = writeln!(out, "ok bye");
                            return;
                        }
                        if writeln!(out, "{}", answer(&runner, line.trim())).is_err() {
                            return;
                        }
                    }
                });
            }
        })
        .expect("spawn the control thread")
}
