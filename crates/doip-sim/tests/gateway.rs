use std::sync::atomic::AtomicBool;
use std::time::Duration;

use doip::{ACTIVATION_CODES, DoipChannel, DoipError, Options, activation_name};
use doip_sim::{Config, Faults, SimHandle, start_network};
use elm::ObdReads;
use isotp::{CanId, Retarget, Transport};
use modules::{CanProbe, Options as ScanOptions, State, by_network, discover};

fn sim(network: &str) -> SimHandle {
    start_network(network, Config::default()).unwrap()
}

fn connect(s: &SimHandle) -> DoipChannel {
    DoipChannel::connect(s.tcp_addr(), Options::default()).unwrap()
}

#[test]
fn discovery_lists_the_vin_logical_address_and_eid() {
    let s = sim("vw-meb");
    let found = doip::discover_at(s.udp_addr().unwrap(), Duration::from_millis(500)).unwrap();
    assert_eq!(found.len(), 1);
    let v = &found[0];
    assert_eq!(v.vin, "WAUZZZF4XXX000001");
    assert_eq!(v.logical, 0x1000);
    assert_eq!(v.eid_text(), "02:00:5E:13:40:01");
    assert_eq!(v.addr.ip(), s.udp_addr().unwrap().ip());
    assert!(
        v.line()
            .contains("VIN WAUZZZF4XXX000001 logical address 1000"),
        "{}",
        v.line()
    );
    s.stop();
}

#[test]
fn discovery_with_nobody_listening_says_what_to_check() {
    let quiet = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = quiet.local_addr().unwrap();
    let e = doip::discover_at(addr, Duration::from_millis(200)).unwrap_err();
    assert!(matches!(e, DoipError::NoneFound { .. }), "{e}");
    assert!(e.to_string().contains("activation line"), "{e}");
}

#[test]
fn routing_activation_succeeds_and_names_the_gateway() {
    let s = sim("ev");
    let c = connect(&s);
    assert_eq!(c.entity(), 0x1000);
    assert_eq!(s.activations(), 1);
    assert!(
        c.describe().contains("logical address 1000"),
        "{}",
        c.describe()
    );
    drop(c);
    s.stop();
}

#[test]
fn each_refused_activation_code_gives_its_own_error() {
    let s = sim("petrol");
    let mut seen = Vec::new();
    for &code in ACTIVATION_CODES
        .iter()
        .filter(|c| **c != doip::ACTIVATION_OK)
    {
        s.set_faults(Faults {
            refuse_activation: Some(code),
            ..Faults::default()
        });
        let e = DoipChannel::connect(s.tcp_addr(), Options::default()).unwrap_err();
        match &e {
            DoipError::Refused { code: got, .. } => assert_eq!(*got, code),
            other => panic!("{code:02X}: {other}"),
        }
        let text = e.to_string();
        assert!(text.contains(&format!("code {code:02X}")), "{text}");
        assert!(text.contains(activation_name(code)), "{text}");
        assert!(!seen.contains(&text), "{text}");
        seen.push(text);
    }
    assert_eq!(s.refusals(), ACTIVATION_CODES.len() - 1);
    s.stop();
}

#[test]
fn an_unknown_tester_address_is_refused_by_the_gateway_itself() {
    let s = sim("petrol");
    let e = DoipChannel::connect(
        s.tcp_addr(),
        Options {
            tester: 0x0123,
            ..Options::default()
        },
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("does not accept tester address 0123"),
        "{e}"
    );
    s.stop();
}

#[test]
fn a_second_tester_on_the_same_address_is_refused() {
    let s = sim("petrol");
    let first = connect(&s);
    let e = DoipChannel::connect(s.tcp_addr(), Options::default()).unwrap_err();
    assert!(matches!(e, DoipError::Refused { code: 0x03, .. }), "{e}");
    drop(first);
    s.stop();
}

#[test]
fn a_silent_gateway_times_out_the_activation() {
    let s = start_network(
        "petrol",
        Config {
            faults: Faults {
                silent_activation: true,
                ..Faults::default()
            },
            ..Config::default()
        },
    )
    .unwrap();
    let e = DoipChannel::connect(
        s.tcp_addr(),
        Options {
            activation_timeout: Duration::from_millis(300),
            ..Options::default()
        },
    )
    .unwrap_err();
    assert!(matches!(e, DoipError::ActivationTimeout { .. }), "{e}");
    s.stop();
}

#[test]
fn uds_read_did_f190_runs_over_doip_unchanged() {
    let s = sim("vw-meb");
    let mut c = connect(&s);
    c.set_target(0x07E5);
    let mut client = uds::UdsClient::new(c);
    let vin = client.read_did(0xF190).unwrap();
    assert_eq!(vin, b"WAUZZZF4XXX000001");
    assert_eq!(client.target(), CanId::logical(0x07E5));
    let name = client.read_did(0xF197).unwrap();
    assert_eq!(name, b"BMS-HV-Battery");
    assert!(s.diagnostics() >= 2);
    s.stop();
}

#[test]
fn a_message_to_an_unknown_logical_address_is_refused_by_name() {
    let s = sim("vw-meb");
    let mut c = connect(&s);
    c.set_target(0x0777);
    let e = c.send(&[0x22, 0xF1, 0x90]).unwrap_err();
    assert!(e.to_string().contains("unknown target address"), "{e}");
    s.stop();
}

#[test]
fn a_missing_acknowledge_times_out_with_the_address() {
    let s = start_network(
        "vw-meb",
        Config {
            faults: Faults {
                no_ack: true,
                ..Faults::default()
            },
            ..Config::default()
        },
    )
    .unwrap();
    let mut c = DoipChannel::connect(
        s.tcp_addr(),
        Options {
            ack_timeout: Duration::from_millis(200),
            ..Options::default()
        },
    )
    .unwrap();
    c.set_target(0x07E5);
    let e = c.send(&[0x22, 0xF1, 0x90]).unwrap_err();
    assert!(e.is_timeout(), "{e}");
    assert!(e.to_string().contains("DoIP 07E5"), "{e}");
    s.stop();
}

#[test]
fn the_client_answers_the_gateway_alive_check() {
    let s = sim("petrol");
    let c = connect(&s);
    assert_eq!(s.alive_check(Duration::from_secs(2)), 1);
    assert_eq!(c.alive_checks_answered(), 1);
    drop(c);
    s.stop();
}

#[test]
fn an_idle_socket_without_activation_is_closed_by_the_gateway() {
    let s = start_network(
        "petrol",
        Config {
            initial_inactivity: Duration::from_millis(200),
            ..Config::default()
        },
    )
    .unwrap();
    let mut raw = std::net::TcpStream::connect(s.tcp_addr()).unwrap();
    raw.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut buf = [0u8; 8];
    let n = std::io::Read::read(&mut raw, &mut buf).unwrap_or(0);
    assert_eq!(n, 0);
    s.stop();
}

#[test]
fn obd_reads_run_over_doip_through_can_obd() {
    let s = sim("petrol");
    let mut obd = doip::open_obd(connect(&s), Duration::from_millis(1000));
    let vin = obd.read_vin().unwrap();
    assert_eq!(vin.len(), 17, "{vin}");
    let found = obd.find_modules().unwrap();
    let names: Vec<String> = found.iter().map(|f| f.ecu.to_string()).collect();
    assert!(names.contains(&"DoIP 07E0".to_string()), "{names:?}");
    assert!(names.contains(&"DoIP 07E1".to_string()), "{names:?}");
    assert!(obd.transport().logical());
    s.stop();
}

#[test]
fn a_modules_scan_over_doip_lists_every_module_behind_the_gateway() {
    for network in ["workshop", "ev", "car29", "vw-meb"] {
        let s = sim(network);
        let expected: Vec<String> = {
            let mut ids: Vec<u16> = s.nodes().iter().map(|n| n.logical).collect();
            let online: Vec<String> = s
                .runner()
                .with(|n| n.info())
                .into_iter()
                .filter(|m| m.online)
                .map(|m| m.name)
                .collect();
            ids.retain(|a| {
                s.nodes()
                    .iter()
                    .any(|n| n.logical == *a && online.contains(&n.name))
            });
            ids.sort();
            ids.into_iter().map(|a| format!("DoIP {a:04X}")).collect()
        };
        let mut obd = doip::open_obd(connect(&s), Duration::from_millis(1000));
        let profile = by_network(network);
        let cancel = AtomicBool::new(false);
        let scan = discover(
            &mut CanProbe::new(&mut obd),
            profile.as_ref(),
            ScanOptions {
                wait: Duration::from_millis(60),
                read_wait: Duration::from_millis(1000),
                ..ScanOptions::default()
            },
            &cancel,
            &mut |_| {},
        );
        let mut answered: Vec<String> = scan
            .modules
            .iter()
            .filter(|m| m.answered())
            .map(|m| m.request.hex())
            .collect();
        answered.sort();
        assert_eq!(answered, expected, "{network}: {:#?}", scan.notes);
        assert!(
            scan.modules
                .iter()
                .filter(|m| m.answered())
                .all(|m| m.state != State::NoAnswer)
        );
        assert!(scan.link.contains("DoIP"), "{}", scan.link);
        if profile.is_none() {
            assert_eq!(scan.buses[0].name, modules::DOIP_BUS);
        }
        s.stop();
    }
}
