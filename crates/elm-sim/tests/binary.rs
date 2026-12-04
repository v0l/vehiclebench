use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn connect(port: u16) -> TcpStream {
    let start = Instant::now();
    loop {
        if let Ok(s) = TcpStream::connect(("127.0.0.1", port)) {
            return s;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "port {port} never opened"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ask(s: &mut TcpStream, cmd: &str) -> String {
    s.write_all(format!("{cmd}\r").as_bytes()).unwrap();
    let mut out = Vec::new();
    let mut b = [0u8; 1];
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    while s.read(&mut b).unwrap() == 1 {
        if b[0] == b'>' {
            break;
        }
        out.push(b[0]);
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn elm_sim_serves_a_network_and_takes_control_commands() {
    let elm_port = free_port();
    let ctl_port = free_port();
    let _server = Server(
        Command::new(env!("CARGO_BIN_EXE_elm-sim"))
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .args([
                "--listen",
                &format!("127.0.0.1:{elm_port}"),
                "--network",
                "data/sim/petrol.toml",
                "--control",
                &format!("127.0.0.1:{ctl_port}"),
            ])
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut elm = connect(elm_port);
    for c in ["ATZ", "ATE0", "ATL0", "ATS0", "ATH1", "ATSP0"] {
        ask(&mut elm, c);
    }
    let r = ask(&mut elm, "0100");
    assert!(r.contains("7E806") && r.contains("7E906"), "{r:?}");
    let mut ctl = connect(ctl_port);
    let mut lines = BufReader::new(ctl.try_clone().unwrap());
    writeln!(ctl, "offline gearbox").unwrap();
    let mut line = String::new();
    lines.read_line(&mut line).unwrap();
    assert_eq!(line, "ok gearbox offline\n");
    let r = ask(&mut elm, "0100");
    assert!(r.contains("7E806") && !r.contains("7E9"), "{r:?}");
    writeln!(ctl, "set engine rpm 2000").unwrap();
    line.clear();
    lines.read_line(&mut line).unwrap();
    assert_eq!(line, "ok engine rpm = 2000\n");
    let r = ask(&mut elm, "010C");
    assert!(r.contains("7E804410C1F40"), "{r:?}");
}

#[test]
fn elm_sim_refuses_a_bad_network_file_with_its_line() {
    let dir = std::env::temp_dir().join(format!("elm-sim-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bad.toml");
    std::fs::write(&path, "[[module]]\nname = \"x\"\nkind = \"radio\"\n").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_elm-sim"))
        .args([
            "--listen",
            "127.0.0.1:0",
            "--network",
            &path.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("line 3:") && err.contains("radio"), "{err}");
}
