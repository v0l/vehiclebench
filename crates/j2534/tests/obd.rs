use std::sync::{Mutex, MutexGuard};

use elm::{CanObd, EcuId, ObdReads, Protocol};
use isotp::CanId;
use j2534::{Device, IsoTpChannel, Library, simulator_library};
use writes::{Function, Gate, ObdCanTarget};

static ONE_DEVICE: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    ONE_DEVICE.lock().unwrap_or_else(|e| e.into_inner())
}

fn device(options: &str) -> Device {
    let lib = Library::load(
        simulator_library().expect("built"),
        "vehiclebench simulator",
    )
    .expect("loads");
    lib.open(Some(options)).expect("opens")
}

fn obd(dev: &Device) -> CanObd<IsoTpChannel> {
    let ch = IsoTpChannel::open(
        dev,
        CanId::standard(0x7E0),
        CanId::standard(0x7E8),
        Some(CanId::standard(0x7DF)),
        500_000,
    )
    .expect("channel");
    let battery_dev = dev.clone();
    CanObd::new(
        ch,
        Protocol {
            number: 6,
            name: "ISO 15765-4 (CAN 11/500) through J2534".into(),
            auto: false,
        },
    )
    .with_battery(Box::new(move || {
        battery_dev
            .battery_millivolts()
            .map(|mv| mv as f32 / 1000.0)
            .map_err(|e| e.to_string())
    }))
}

#[test]
fn obd_reads_work_over_a_j2534_iso15765_channel() {
    let _one = serial();
    let dev = device("network=petrol");
    let mut obd = obd(&dev);
    let pids = obd.supported_pids().expect("01 00");
    assert!(pids.contains(&0x0C), "{pids:02X?}");
    assert_eq!(obd.read_vin().expect("09 02"), "SIMPETROL00000001");
    let modules = obd.find_modules().expect("scan");
    let ids: Vec<EcuId> = modules.iter().map(|m| m.ecu).collect();
    assert_eq!(ids, vec![EcuId::Can(0x7E8), EcuId::Can(0x7E9)]);
    assert!(modules[0].uds);
    let dtcs = obd.read_dtcs().expect("03 and 07");
    assert!(!dtcs.stored.is_empty());
    let rpm = obd.read_pid(0x0C).expect("01 0C");
    assert_eq!(rpm.name, "Engine speed");
    assert!((obd.battery_volts().unwrap() - 12.6).abs() < 0.01);
}

#[test]
fn a_gated_obd_clear_over_j2534_is_done_only_from_the_ecus_reply() {
    let _one = serial();
    let dev = device("network=petrol;allow_clear=1");
    let mut obd = obd(&dev);
    assert!(!obd.read_dtcs().unwrap().stored.is_empty());
    let mut gate = Gate::on();
    let ecu = CanId::standard(0x7E0);
    let allow = gate.allow(ecu, &Function::ObdClear, "7E0").expect("token");
    let report = {
        let mut target = ObdCanTarget::new(&mut obd, ecu).expect("target");
        gate.run(&mut target, Some(&allow), &Function::ObdClear)
    };
    assert!(report.done(), "{}", report.text());
    assert_eq!(report.battery, Some(12.6));
    let after = obd.read_dtcs().unwrap();
    let engine = after
        .stored
        .iter()
        .find(|g| g.ecu == EcuId::Can(0x7E8))
        .map(|g| g.codes.len())
        .unwrap_or(0);
    assert_eq!(engine, 0);
}

#[test]
fn an_obd_clear_refused_by_the_ecu_is_not_done() {
    let _one = serial();
    let dev = device("network=petrol;refuse_clear=1");
    let mut obd = obd(&dev);
    let mut gate = Gate::on();
    let ecu = CanId::standard(0x7E0);
    let allow = gate.allow(ecu, &Function::ObdClear, "7E0").expect("token");
    let mut target = ObdCanTarget::new(&mut obd, ecu).expect("target");
    let report = gate.run(&mut target, Some(&allow), &Function::ObdClear);
    assert!(!report.done());
    assert_eq!(report.nrc(), Some(0x22), "{}", report.text());
}

#[test]
fn a_low_battery_refuses_the_clear_before_anything_is_sent() {
    let _one = serial();
    let dev = device("network=petrol;allow_clear=1;volts=11.0");
    let mut obd = obd(&dev);
    let mut gate = Gate::on();
    let ecu = CanId::standard(0x7E0);
    let allow = gate.allow(ecu, &Function::ObdClear, "7E0").expect("token");
    let mut target = ObdCanTarget::new(&mut obd, ecu).expect("target");
    let report = gate.run(&mut target, Some(&allow), &Function::ObdClear);
    assert!(!report.sent(), "{}", report.text());
}
