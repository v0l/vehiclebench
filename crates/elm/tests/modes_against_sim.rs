use std::time::Duration;

use elm::{EcuId, Elm, ObdReads, Timeouts};
use elm_sim::{Bus, Car, Profile, spawn};
use obd::{Dtc, Ignition, LimitKind, MonitorId};

fn fast() -> Timeouts {
    Timeouts {
        command: Duration::from_millis(500),
        reset: Duration::from_millis(800),
        search: Duration::from_secs(2),
        recover: Duration::from_millis(400),
    }
}

fn connected(car: Car) -> (Elm<link::PipeLink>, elm_sim::SimHandle) {
    let (link, sim) = spawn(Profile::genuine(), car);
    let mut elm = Elm::with_timeouts(link, fast());
    elm.initialize().unwrap();
    elm.detect_protocol().unwrap();
    (elm, sim)
}

#[test]
fn freeze_frame_names_its_code_and_values() {
    let (mut elm, _sim) = connected(Car::default());
    let frames = elm.read_freeze_frames(0).unwrap();
    assert_eq!(frames.len(), 1);
    let f = &frames[0];
    assert_eq!(f.ecu, EcuId::Can(0x7E8));
    assert_eq!(f.frame, 0);
    assert_eq!(f.dtc, Dtc::parse("P0133"));
    let got: Vec<(u8, f64)> = f.readings.iter().map(|r| (r.pid, r.value)).collect();
    assert_eq!(got.len(), 4);
    assert_eq!(got[1], (0x05, 85.0));
    assert_eq!(got[2], (0x0C, 2100.0));
    assert_eq!(got[3], (0x0D, 64.0));
    assert!((got[0].1 - 47.06).abs() < 0.3, "{got:?}");
    assert!(f.unread.is_empty());
    assert!(elm.read_freeze_frames(1).unwrap().is_empty());
}

#[test]
fn freeze_frames_on_a_legacy_bus() {
    let car = Car {
        bus: Bus::Iso9141,
        uds: None,
        ..Car::default()
    };
    let (mut elm, _sim) = connected(car);
    let frames = elm.read_freeze_frames(0).unwrap();
    assert_eq!(frames[0].dtc, Dtc::parse("P0133"));
    assert_eq!(frames[0].readings.len(), 4);
}

#[test]
fn readiness_reports_mil_count_and_monitors() {
    let (mut elm, _sim) = connected(Car::default());
    let r = elm.read_readiness().unwrap();
    assert_eq!(r.len(), 1);
    let s = &r[0].status;
    assert!(s.mil);
    assert_eq!(s.dtc_count, 3);
    assert_eq!(s.ignition, Ignition::Spark);
    let evap = s.monitors.iter().find(|m| m.id == MonitorId::Evap).unwrap();
    assert!(evap.supported && !evap.complete);
    assert_eq!(s.not_complete(), 1);
    let cycle = r[0].this_cycle.as_ref().unwrap();
    let cat = cycle.iter().find(|m| m.id == MonitorId::Catalyst).unwrap();
    assert!(!cat.complete);
}

#[test]
fn readiness_of_a_diesel_without_drive_cycle_pid() {
    let car = Car {
        monitors: obd::MonitorSetup {
            ignition: Ignition::Compression,
            supported: vec![
                MonitorId::Misfire,
                MonitorId::FuelSystem,
                MonitorId::Components,
                MonitorId::NmhcCatalyst,
                MonitorId::PmFilter,
            ],
            incomplete: vec![MonitorId::PmFilter],
            this_cycle: None,
        },
        ..Car::default()
    };
    let (mut elm, _sim) = connected(car);
    let r = elm.read_readiness().unwrap();
    assert_eq!(r[0].status.ignition, Ignition::Compression);
    assert!(r[0].this_cycle.is_none());
    let pm = r[0]
        .status
        .monitors
        .iter()
        .find(|m| m.id == MonitorId::PmFilter)
        .unwrap();
    assert!(pm.supported && !pm.complete);
}

#[test]
fn mode_06_on_can_scales_each_result() {
    let (mut elm, _sim) = connected(Car::default());
    let t = elm.read_tests().unwrap();
    assert_eq!(t.len(), 1);
    let r = &t[0].results;
    assert_eq!(r.len(), 6, "{r:?}");
    assert!(t[0].legacy.is_empty());
    assert_eq!((r[0].mid, r[0].tid, r[0].unit), (0x01, 0x01, "mV"));
    assert!((r[0].value - 450.18).abs() < 0.01);
    let signed = r.iter().find(|x| x.uas == 0x96).unwrap();
    assert!((signed.value - -12.5).abs() < 1e-9);
    assert!(signed.passed());
    let failed: Vec<(u8, u8)> = r
        .iter()
        .filter(|x| !x.passed())
        .map(|x| (x.mid, x.tid))
        .collect();
    assert_eq!(failed, vec![(0x21, 0x80)]);
}

#[test]
fn mode_06_on_a_legacy_bus_stays_raw() {
    let car = Car {
        bus: Bus::Iso9141,
        uds: None,
        ..Car::default()
    };
    let (mut elm, _sim) = connected(car);
    let t = elm.read_tests().unwrap();
    assert!(t[0].results.is_empty());
    let l = &t[0].legacy;
    assert_eq!(l.len(), 3);
    assert_eq!(
        (l[1].tid, l[1].cid, l[1].limit_kind),
        (0x01, 0x12, LimitKind::Min)
    );
    assert!(!l[2].passed());
}

#[test]
fn clear_resets_monitors_and_drops_frames_and_results() {
    let car = Car {
        allow_clear: true,
        ..Car::default()
    };
    let (mut elm, sim) = connected(car);
    sim.car.lock().unwrap().answer(&[0x04]);
    assert!(elm.read_freeze_frames(0).unwrap().is_empty());
    assert!(elm.read_tests().unwrap().is_empty());
    let r = elm.read_readiness().unwrap();
    assert!(!r[0].status.mil);
    assert_eq!(r[0].status.not_complete(), 5);
}
