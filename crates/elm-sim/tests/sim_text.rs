use std::time::Duration;

use elm_sim::{Bus, Car, Profile, spawn};
use link::{Link, LinkError};

fn ask(link: &mut impl Link, cmd: &str) -> String {
    link.send(format!("{cmd}\r").as_bytes()).unwrap();
    String::from_utf8(link.read_until(b'>').unwrap()).unwrap()
}

#[test]
fn reset_echoes_and_prints_banner() {
    let (mut l, _sim) = spawn(Profile::genuine(), Car::default());
    let r = ask(&mut l, "ATZ");
    assert!(r.starts_with("ATZ"), "{r:?}");
    assert!(r.contains("ELM327 v2.1"), "{r:?}");
}

#[test]
fn echo_off_then_search_then_data() {
    let (mut l, _sim) = spawn(Profile::genuine(), Car::default());
    ask(&mut l, "ATZ");
    assert_eq!(ask(&mut l, "ATE0"), "ATE0\r\nOK\r\n\r\n");
    assert_eq!(ask(&mut l, "ATL0"), "OK\r\r");
    ask(&mut l, "ATS0");
    assert_eq!(ask(&mut l, "ATSP0"), "OK\r\r");
    assert_eq!(ask(&mut l, "010C"), "SEARCHING...\r410C1AF8\r\r");
    assert_eq!(ask(&mut l, "010C"), "410C1AF8\r\r");
    assert_eq!(ask(&mut l, "ATDPN"), "A6\r\r");
}

#[test]
fn headers_and_multi_frame_vin() {
    let (mut l, _sim) = spawn(Profile::genuine(), Car::default());
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    let r = ask(&mut l, "0902");
    assert_eq!(
        r,
        "SEARCHING...\r014\r0: 49 02 01 31 44 34\r1: 47 50 30 30 52 35 35\r2: 42 31 32 33 34 35 36\r\r"
    );
    ask(&mut l, "ATH1");
    let r = ask(&mut l, "0902");
    assert!(
        r.starts_with("7E8 10 14 49 02 01 31 44 34\r7E8 21 "),
        "{r:?}"
    );
}

#[test]
fn clear_is_refused_unless_allowed() {
    let (mut l, sim) = spawn(Profile::genuine(), Car::default());
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    assert!(ask(&mut l, "04").contains("7F 04 22"));
    assert_eq!(sim.car.lock().unwrap().stored.len(), 2);
    sim.car.lock().unwrap().allow_clear = true;
    assert!(ask(&mut l, "04").contains("44"));
    assert!(sim.car.lock().unwrap().stored.is_empty());
}

#[test]
fn clone_drops_consecutive_frames_and_lacks_v21_commands() {
    let (mut l, _sim) = spawn(Profile::clone_v21(), Car::default());
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    assert!(ask(&mut l, "ATZ").contains("ELM327 v2.1"));
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    assert_eq!(ask(&mut l, "ATCTM1"), "?\r\r");
    assert_eq!(ask(&mut l, "AT@1"), "?\r\r");
    let r = ask(&mut l, "0902");
    assert_eq!(r, "SEARCHING...\r014\r0: 49 02 01 31 44 34\r\r");
}

#[test]
fn iso9141_car_legacy_lines() {
    let car = Car {
        bus: Bus::Iso9141,
        ..Car::default()
    };
    let (mut l, _sim) = spawn(Profile::genuine(), car);
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    ask(&mut l, "ATSP3");
    let r = ask(&mut l, "0902");
    assert!(
        r.starts_with("BUS INIT: ...OK\r49 02 01 00 00 00 31\r"),
        "{r:?}"
    );
    assert!(ask(&mut l, "03").contains("43 01 33 04 20 00 00"));
}

#[test]
fn slow_profile_delays_and_a_new_byte_stops_it() {
    let (mut l, _sim) = spawn(Profile::slow(), Car::default());
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    l.set_timeout(Duration::from_millis(100));
    l.send(b"010C\r").unwrap();
    assert!(matches!(l.read_until(b'>'), Err(LinkError::Timeout { .. })));
    l.send(b"\r").unwrap();
    l.set_timeout(Duration::from_secs(2));
    let r = String::from_utf8(l.read_until(b'>').unwrap()).unwrap();
    assert!(r.contains("STOPPED"), "{r:?}");
}

#[test]
fn no_car_is_unable_to_connect() {
    let car = Car {
        bus: Bus::Absent,
        ..Car::default()
    };
    let (mut l, _sim) = spawn(Profile::genuine(), car);
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    assert_eq!(ask(&mut l, "0100"), "SEARCHING...\rUNABLE TO CONNECT\r\r");
}

#[test]
fn permanent_codes_and_calibration_info() {
    let (mut l, _sim) = spawn(Profile::genuine(), Car::default());
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    assert!(ask(&mut l, "0A").contains("4A 01 04 20"));
    assert!(ask(&mut l, "0900").contains("49 00 54 00 00 00"));
    let r = ask(&mut l, "0904");
    assert!(r.contains("49 04 02 53 49"), "{r:?}");
    let r = ask(&mut l, "0906");
    assert!(
        r.contains("0: 49 06 02 12 34 AB\r1: CD 0F 1E 2D 3C"),
        "{r:?}"
    );
}

#[test]
fn kwp_fast_init_with_a_physical_header() {
    let car = Car {
        bus: Bus::KwpFast,
        ..Car::default()
    };
    let (mut l, sim) = spawn(Profile::genuine(), car);
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    assert_eq!(ask(&mut l, "ATSI"), "?\r\r");
    assert_eq!(ask(&mut l, "ATSP5"), "OK\r\r");
    assert_eq!(ask(&mut l, "ATKW"), "?\r\r");
    assert_eq!(ask(&mut l, "ATSH8110F1"), "OK\r\r");
    assert_eq!(ask(&mut l, "ATFI"), "BUS INIT: OK\r\r");
    assert_eq!(ask(&mut l, "ATKW"), "1:EB 2:8F\r\r");
    ask(&mut l, "ATH1");
    let r = ask(&mut l, "1A91");
    assert_eq!(r, "8B F1 10 5A 91 53 49 4D 2D 48 57 2D 30 31 BA\r\r");
    ask(&mut l, "ATH0");
    assert_eq!(ask(&mut l, "1A99"), "7F 1A 31\r\r");
    let log = sim.car.lock().unwrap().bus_log.clone();
    assert!(
        log.contains(&"tester 82 10 F1 1A 91 2E".to_string()),
        "{log:?}"
    );
    let ecu = sim.car.lock().unwrap().kline.clone().unwrap();
    assert!(
        ecu.lock().unwrap().ignored.is_empty(),
        "{:?}",
        ecu.lock().unwrap().ignored
    );
}

#[test]
fn kwp_slow_init_and_the_wrong_init() {
    let car = Car {
        bus: Bus::Kwp5Baud,
        ..Car::default()
    };
    let (mut l, _sim) = spawn(Profile::genuine(), car);
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    ask(&mut l, "ATSP5");
    assert_eq!(ask(&mut l, "ATFI"), "BUS INIT: ERROR\r\r");
    ask(&mut l, "ATSP4");
    assert_eq!(ask(&mut l, "ATFI"), "?\r\r");
    assert_eq!(ask(&mut l, "ATIIA7A"), "OK\r\r");
    assert_eq!(ask(&mut l, "ATSI"), "BUS INIT: ...ERROR\r\r");
    ask(&mut l, "ATIIA33");
    assert_eq!(ask(&mut l, "ATSI"), "BUS INIT: ...OK\r\r");
    assert_eq!(ask(&mut l, "ATKW"), "1:6B 2:8F\r\r");
    assert_eq!(ask(&mut l, "1840FF00"), "58 02 01 33 E0 03 00 60\r\r");
    assert_eq!(ask(&mut l, "03"), "43 01 33 04 20 00 00\r\r");
}

#[test]
fn kwp_bus_found_by_the_search_and_pending_answers() {
    let car = Car {
        bus: Bus::KwpFast,
        ..Car::default()
    };
    let (mut l, _sim) = spawn(Profile::genuine(), car);
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    assert_eq!(ask(&mut l, "0100"), "SEARCHING...\r41 00 98 1A 80 13\r\r");
    assert_eq!(ask(&mut l, "ATDPN"), "A5\r\r");
    ask(&mut l, "ATSH8110F1");
    assert_eq!(ask(&mut l, "2102"), "7F 21 78\r61 02 82\r\r");
}

#[test]
fn moving_car_changes_engine_speed_between_reads() {
    let car = Car {
        moving: true,
        ..Car::default()
    };
    let (mut l, _sim) = spawn(Profile::genuine(), car);
    ask(&mut l, "ATE0");
    ask(&mut l, "ATL0");
    let first = ask(&mut l, "010C");
    let second = ask(&mut l, "010C");
    assert_ne!(first, second);
    assert_eq!(ask(&mut l, "0105"), "41 05 82\r\r");
}
