use std::path::{Path, PathBuf};
use std::time::Duration;

use calib::{BackupStore, Definition, LimitSet, Rule, TuneRecord, save_tune, write};
use can_net_sim::flash::ROUTINE_ERASE;
use can_net_sim::realtime::NetPort;
use can_net_sim::shipped::shipped;
use can_net_sim::{Network, Runner, parse};
use isotp::{CanChannel, CanId, IsoTpConfig};
use uds::{Timing, UdsClient};
use writes::*;

const ECU: CanId = CanId::standard(0x7E0);

struct Bench {
    runner: Runner,
    client: UdsClient<CanChannel<NetPort>>,
    dir: tempfile::TempDir,
    family: Family,
}

fn timing() -> Timing {
    Timing {
        p2: Duration::from_millis(150),
        p2_star: Duration::from_millis(2000),
        max_pending: Duration::from_secs(10),
    }
}

impl Bench {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(edit: impl FnOnce(&mut can_net_sim::FlashFaults)) -> Self {
        let mut file = parse(shipped("flash").unwrap().text).unwrap();
        edit(
            &mut file
                .modules
                .iter_mut()
                .find(|m| m.name == "engine")
                .unwrap()
                .flash
                .as_mut()
                .unwrap()
                .faults,
        );
        let runner = Runner::start(Network::new(file));
        let port = runner.port("flash test");
        let client =
            UdsClient::with_timing(CanChannel::new(port, IsoTpConfig::obd_11bit(0)), timing());
        Bench {
            runner,
            client,
            dir: tempfile::tempdir().unwrap(),
            family: Family::by_name("simflash").unwrap(),
        }
    }

    fn store_root(&self) -> PathBuf {
        self.dir.path().join("backups")
    }

    fn memory(&self) -> Vec<u8> {
        self.runner
            .with(|n| n.flash("engine").unwrap().memory.clone())
    }

    fn valid(&self) -> bool {
        self.runner.with(|n| n.flash("engine").unwrap().valid)
    }

    fn faults(&self, edit: impl FnOnce(&mut can_net_sim::FlashFaults)) {
        self.runner
            .with(|n| edit(n.flash_mut("engine").unwrap().faults_mut()));
    }

    fn read(&mut self) -> EcuRead {
        let family = self.family.clone();
        read_ecu(&mut self.client, &family, &mut |_| {}).unwrap()
    }

    fn backup(&mut self) -> EcuRead {
        let read = self.read();
        let out = self.dir.path().join("stock.bin");
        let saved = save_read(&read, &out, &self.store_root()).unwrap();
        assert!(matches!(saved.backup, BackupNote::Kept(_)), "{saved:?}");
        read
    }

    fn tune(&self, stock: &[u8], idle: f64) -> (Vec<u8>, TuneRecord, Definition) {
        let def = self.family.calibration().unwrap();
        let store = BackupStore::new(self.store_root());
        let read_id = calib::EcuIdentity {
            hardware: "SIMFLASH-HW-0001".into(),
            software: "SIMFLASH-SW-0100".into(),
            vin: "SIMFLASH000000001".into(),
        };
        let (backup, kept) = store.load(&read_id).unwrap();
        assert_eq!(kept, stock);
        let mut new = stock.to_vec();
        write(&def, &mut new, "Idle target", &[idle]).unwrap();
        let record = save_tune(&def, &LimitSet::builtin(), &backup, stock, &mut new, &[]).unwrap();
        (new, record, def)
    }

    #[allow(clippy::too_many_arguments)]
    fn flash(
        &mut self,
        gate: &mut Gate,
        allow: Option<&Allow>,
        image: &[u8],
        source: Source,
        battery: Option<BatteryRange>,
        cancel: Cancel,
        progress: &mut dyn FnMut(Step),
    ) -> FlashReport {
        let root = self.store_root();
        let store = BackupStore::new(&root);
        let family = self.family.clone();
        let mut f = Flasher {
            client: &mut self.client,
            battery: ecu_battery,
            gate,
        };
        f.write(
            allow,
            FlashJob {
                family: &family,
                store: &store,
                store_root: &root,
                image,
                source,
                battery,
                cancel,
            },
            progress,
        )
    }

    fn write_tune(&mut self, image: &[u8], record: &TuneRecord, def: &Definition) -> FlashReport {
        let mut gate = Gate::on();
        let allow = gate.allow(ECU, &self.family.function(), "7E0").unwrap();
        self.flash(
            &mut gate,
            Some(&allow),
            image,
            tune_source(record, def),
            Some(shop_battery()),
            Cancel::default(),
            &mut |_| {},
        )
    }

    fn restore(&mut self, stock: &[u8]) -> FlashReport {
        let mut gate = Gate::on();
        let allow = gate.allow(ECU, &self.family.function(), "7E0").unwrap();
        self.flash(
            &mut gate,
            Some(&allow),
            stock,
            Source::Restore,
            Some(shop_battery()),
            Cancel::default(),
            &mut |_| {},
        )
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.runner.stop();
    }
}

fn shop_battery() -> BatteryRange {
    BatteryRange {
        min: 12.0,
        max: 14.8,
    }
}

fn tune_source(record: &TuneRecord, def: &Definition) -> Source {
    Source::tune(record.clone(), def.clone(), LimitSet::builtin())
}

fn refused(r: &FlashReport) -> &Refused {
    match &r.outcome {
        FlashOutcome::Refused(why) => why,
        other => panic!("expected a refusal, got {other:?}: {}", r.text()),
    }
}

fn erases(b: &Bench) -> u32 {
    b.runner.with(|n| n.flash("engine").unwrap().erases)
}

#[test]
fn a_read_gives_a_byte_identical_image_with_its_identity_hashed_beside_it() {
    let mut b = Bench::new();
    let mut steps = Vec::new();
    let family = b.family.clone();
    let read = read_ecu(&mut b.client, &family, &mut |s| steps.push(s)).unwrap();
    assert_eq!(read.image, b.memory());
    assert_eq!(read.image.len(), 4096);
    assert_eq!(read.identity.hardware, "SIMFLASH-HW-0001");
    assert_eq!(read.identity.software, "SIMFLASH-SW-0100");
    assert_eq!(read.identity.vin, "SIMFLASH000000001");
    assert_eq!(read.record.sha256, calib::sha256(&read.image));
    assert_eq!(read.record.identity_sha256, identity_hash(&read.identity));
    let last = steps.last().unwrap();
    assert_eq!(
        (last.stage, last.done, last.total),
        (Stage::Read, 4096, 4096)
    );
    let out = b.dir.path().join("reads/engine.bin");
    let saved = save_read(&read, &out, &b.store_root()).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b.memory());
    let text = std::fs::read_to_string(record_path(&out)).unwrap();
    let back: ReadRecord = toml::from_str(&text).unwrap();
    assert_eq!(back, read.record);
    let BackupNote::Kept(dir) = &saved.backup else {
        panic!("{saved:?}");
    };
    assert_eq!(std::fs::read(dir.join("stock.bin")).unwrap(), read.image);
    let (_, kept) = BackupStore::new(b.store_root())
        .load(&read.identity)
        .unwrap();
    assert_eq!(kept, read.image);
    let again = save_read(&b.read(), &out, &b.store_root()).unwrap();
    assert!(matches!(again.backup, BackupNote::AlreadyKept(_)));
}

#[test]
fn a_tune_is_erased_transferred_checked_and_read_back_byte_for_byte() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    let mut stages = Vec::new();
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &b.family.function(), "7E0").unwrap();
    let r = b.flash(
        &mut gate,
        Some(&allow),
        &new,
        tune_source(&record, &def),
        Some(shop_battery()),
        Cancel::default(),
        &mut |s| {
            if stages.last() != Some(&s.stage) {
                stages.push(s.stage);
            }
        },
    );
    assert!(r.done(), "{}", r.text());
    assert_eq!(b.memory(), new);
    assert!(b.valid());
    assert_eq!(
        stages,
        vec![
            Stage::Identity,
            Stage::Checks,
            Stage::Unlock,
            Stage::Erase,
            Stage::Transfer,
            Stage::Check,
            Stage::ReadBack,
            Stage::Reset
        ]
    );
    assert_eq!(r.battery, Some(12.6));
    assert_eq!(r.session, Some(0x02));
    let confirmed = r.confirmed.join("\n");
    for want in [
        "erase: 71 01 FF 00 00",
        "request download: 74 20 01 02",
        "transfer data: 16 blocks confirmed",
        "transfer exit: 77",
        "check routine: 71 01 02 02 00",
        "read back: 4096 bytes match",
        "reset: 51 01",
    ] {
        assert!(confirmed.contains(want), "{want}\n{confirmed}");
    }
    assert!(
        r.text()
            .starts_with("done: control unit 7E0 confirmed the erase")
    );
}

#[test]
fn writes_are_off_by_default_and_a_write_without_a_token_is_refused_before_anything_is_sent() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    let sent_before = b.client.log().len();
    let mut off = Gate::off();
    let r = b.flash(
        &mut off,
        None,
        &new,
        tune_source(&record, &def),
        Some(shop_battery()),
        Cancel::default(),
        &mut |_| {},
    );
    assert_eq!(refused(&r), &Refused::Gate(Refusal::WritesOff));
    assert!(r.text().contains("not sent: flash 4096 bytes at 00080000 of a simflash control unit (UDS 31, 34, 36, 37) on 7E0: writes to the car are off"), "{}", r.text());
    let mut on = Gate::on();
    let r = b.flash(
        &mut on,
        None,
        &new,
        tune_source(&record, &def),
        Some(shop_battery()),
        Cancel::default(),
        &mut |_| {},
    );
    assert_eq!(refused(&r), &Refused::Gate(Refusal::NoToken));
    assert!(r.text().ends_with("no confirmation for this write; each write needs a confirmation that names the control unit"), "{}", r.text());
    assert_eq!(b.client.log().len(), sent_before);
    let mut other = Gate::on();
    let allow = other
        .allow(CanId::standard(0x7E1), &b.family.function(), "7E1")
        .unwrap();
    let r = b.flash(
        &mut other,
        Some(&allow),
        &new,
        tune_source(&record, &def),
        Some(shop_battery()),
        Cancel::default(),
        &mut |_| {},
    );
    assert!(
        r.text()
            .contains("the confirmation names control unit 7E1, but this write goes to 7E0"),
        "{}",
        r.text()
    );
    assert_eq!(b.memory(), stock);
    assert_eq!(erases(&b), 0);
}

#[test]
fn a_battery_range_the_user_has_not_set_refuses_the_flash() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &b.family.function(), "7E0").unwrap();
    let r = b.flash(
        &mut gate,
        Some(&allow),
        &new,
        tune_source(&record, &def),
        None,
        Cancel::default(),
        &mut |_| {},
    );
    assert_eq!(refused(&r), &Refused::Gate(Refusal::BatteryNotSet));
    assert!(r.text().ends_with("no battery range is set for flashing; set the lowest battery voltage you accept for a flash in the settings first"), "{}", r.text());
    let allow = gate.allow(ECU, &b.family.function(), "7E0").unwrap();
    let r = b.flash(
        &mut gate,
        Some(&allow),
        &new,
        tune_source(&record, &def),
        Some(BatteryRange {
            min: 13.2,
            max: 14.8,
        }),
        Cancel::default(),
        &mut |_| {},
    );
    assert!(
        matches!(refused(&r), Refused::Gate(Refusal::BatteryLow { .. })),
        "{}",
        r.text()
    );
    assert!(
        r.text().ends_with(
            "the battery reads 12.6 V, below 13.2 V; charge it or connect a charger first"
        ),
        "{}",
        r.text()
    );
    assert_eq!(erases(&b), 0);
    assert_eq!(b.memory(), stock);
}

#[test]
fn a_tune_for_another_ecu_identity_is_refused() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, mut record, def) = b.tune(&stock, 900.0);
    record.base.software = "OTHER-SW-0200".into();
    let r = b.write_tune(&new, &record, &def);
    let why = refused(&r);
    assert_eq!(why.rule(), Some(Rule::Identity));
    assert!(r.text().contains("ECU: ECU identity rule: the tune is for hardware SIMFLASH-HW-0001 software OTHER-SW-0200, the ECU reports hardware SIMFLASH-HW-0001 software SIMFLASH-SW-0100"), "{}", r.text());
    assert_eq!(erases(&b), 0);
}

#[test]
fn a_flash_without_a_stock_backup_on_disk_is_refused() {
    let mut b = Bench::new();
    let stock = b.read().image;
    let mut new = stock.clone();
    new[0x10] = 90;
    can_net_sim::flash::seal(&mut new);
    let r = b.restore(&new);
    assert_eq!(refused(&r).rule(), Some(Rule::Backup));
    assert!(r.text().contains("ECU: stock backup rule: no stock image of hardware SIMFLASH-HW-0001 software SIMFLASH-SW-0100 VIN SIMFLASH000000001 is on disk; read the full stock image first"), "{}", r.text());
    assert_eq!(erases(&b), 0);
}

#[test]
fn a_tune_whose_checksum_is_wrong_is_refused() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (mut new, record, def) = b.tune(&stock, 900.0);
    new[0x200] ^= 0x01;
    let mut fixed = record.clone();
    fixed.image_sha256 = calib::sha256(&new);
    let r = b.write_tune(&new, &fixed, &def);
    assert_eq!(refused(&r).rule(), Some(Rule::Checksum), "{}", r.text());
    assert!(
        r.text()
            .contains("flash CRC: checksum rule: crc32 over 0x0 to 0xffc is"),
        "{}",
        r.text()
    );
    let r = b.write_tune(&new, &record, &def);
    assert!(
        r.text().contains(
            "image: ECU identity rule: the image is not the one recorded when the tune was saved"
        ),
        "{}",
        r.text()
    );
    assert_eq!(erases(&b), 0);
    assert_eq!(b.memory(), stock);
}

#[test]
fn a_family_with_no_simulator_key_is_refused_and_names_why() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    b.family.simulator_key = None;
    let r = b.restore(&stock);
    assert!(r.text().ends_with("no seed and key for the simflash family is shipped. vehiclebench carries only the simulator's own key, never a maker algorithm"), "{}", r.text());
    assert!(Family::from_toml(&SHIPPED_FAMILIES[0].1.replace("\"add\"", "\"maker\"")).is_err());
}

#[test]
fn a_cancel_before_the_erase_stops_cleanly_and_after_it_is_refused() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    let cancel = Cancel::default();
    let mut gate = Gate::on();
    let allow = gate.allow(ECU, &b.family.function(), "7E0").unwrap();
    let c = cancel.clone();
    let r = b.flash(
        &mut gate,
        Some(&allow),
        &new,
        tune_source(&record, &def),
        Some(shop_battery()),
        cancel,
        &mut |s| {
            if s.stage == Stage::Unlock {
                c.request().unwrap();
            }
        },
    );
    assert_eq!(refused(&r), &Refused::Cancelled);
    assert!(
        r.text()
            .ends_with("cancelled before anything was erased; the control unit is unchanged")
    );
    assert_eq!(erases(&b), 0);
    assert_eq!(b.memory(), stock);

    let cancel = Cancel::default();
    let c = cancel.clone();
    let mut answers = Vec::new();
    let allow = gate.allow(ECU, &b.family.function(), "7E0").unwrap();
    let r = b.flash(
        &mut gate,
        Some(&allow),
        &new,
        tune_source(&record, &def),
        Some(shop_battery()),
        cancel,
        &mut |s| {
            if s.stage == Stage::Transfer && s.done > 0 && answers.is_empty() {
                answers.push(c.request());
            }
        },
    );
    assert_eq!(answers, vec![Err(CANCEL_REFUSED.to_string())]);
    assert!(r.done(), "{}", r.text());
    assert_eq!(b.memory(), new);
}

#[test]
fn a_power_loss_mid_write_is_detected_and_the_restore_path_recovers_the_simulator() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    b.faults(|f| f.power_loss_block = Some(5));
    let r = b.write_tune(&new, &record, &def);
    assert!(!r.done());
    assert!(r.erased(), "{}", r.text());
    let FlashOutcome::NotDone {
        stage, recovery, ..
    } = &r.outcome
    else {
        panic!("{}", r.text());
    };
    assert_eq!(*stage, Stage::Transfer);
    assert!(recovery.restarted, "{}", r.text());
    assert!(recovery.answering, "{}", r.text());
    assert_eq!(
        recovery.options,
        vec![RecoveryOption::Retry, RecoveryOption::Restore]
    );
    let text = r.text();
    assert!(
        text.contains("stopped at transfer: block 5 at 00080400 (1024 of 4096 bytes sent)"),
        "{text}"
    );
    assert!(text.contains("the flash was erased and the new image is not complete, so the engine will not start until a good image is written. The control unit restarted during the write"), "{text}");
    assert!(text.contains("Retry the same write, or restore the stock backup with vehiclebench ecu restore --confirm 7E0"), "{text}");
    assert!(!b.valid());
    assert_ne!(b.memory(), stock);
    let r = b.restore(&stock);
    assert!(r.done(), "{}", r.text());
    assert_eq!(b.memory(), stock);
    assert!(b.valid());
}

#[test]
fn a_dropped_frame_is_sent_again_and_the_write_completes() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    b.faults(|f| f.drop_block = Some(3));
    let r = b.write_tune(&new, &record, &def);
    assert!(r.done(), "{}", r.text());
    assert!(
        r.notes
            .iter()
            .any(|n| n == "block 3 at 00080200 got no answer and was sent again"),
        "{:?}",
        r.notes
    );
    assert_eq!(b.memory(), new);
}

#[test]
fn a_refused_erase_routine_leaves_the_flash_untouched_and_says_so() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    b.faults(|f| f.refuse_routine = Some(ROUTINE_ERASE));
    let r = b.write_tune(&new, &record, &def);
    assert!(!r.done());
    assert!(!r.erased(), "{}", r.text());
    assert!(r.text().contains("stopped at erase: 7E8 refused service 31: NRC 22 conditionsNotCorrect. nothing was erased, so the control unit still holds its old calibration"), "{}", r.text());
    assert_eq!(b.memory(), stock);
    assert!(b.valid());
}

#[test]
fn a_read_back_mismatch_reports_not_done_even_when_every_reply_was_positive() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    b.faults(|f| {
        f.stuck_byte = Some(0x10);
        f.blind_check = true;
    });
    let r = b.write_tune(&new, &record, &def);
    assert!(!r.done(), "{}", r.text());
    assert_eq!(r.headline(), "not done");
    let text = r.text();
    assert!(text.contains("stopped at read back: the read back differs from the image at 00080010: the control unit holds FF, the image 5A"), "{text}");
    assert!(
        r.confirmed
            .iter()
            .any(|c| c.starts_with("check routine: 71 01 02 02 00"))
    );
    assert!(
        text.contains("Retry the same write, or restore the stock backup"),
        "{text}"
    );
}

#[test]
fn a_check_routine_failure_reports_not_done() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let (new, record, def) = b.tune(&stock, 900.0);
    b.faults(|f| f.stuck_byte = Some(0x10));
    let r = b.write_tune(&new, &record, &def);
    assert!(!r.done());
    assert!(r.text().contains("stopped at check routine: the control unit's check routine reports the memory does not verify (result 01)"), "{}", r.text());
}

#[test]
fn a_restore_writes_only_the_kept_stock_image() {
    let mut b = Bench::new();
    let stock = b.backup().image;
    let mut other = stock.clone();
    other[0x10] = 77;
    can_net_sim::flash::seal(&mut other);
    let r = b.restore(&other);
    assert!(
        r.text()
            .ends_with("a restore writes only the stock image kept for this control unit"),
        "{}",
        r.text()
    );
    let r = b.restore(&stock[..100]);
    assert!(
        r.text()
            .ends_with("the image has 100 bytes, the simflash flash area holds 4096"),
        "{}",
        r.text()
    );
    assert_eq!(erases(&b), 0);
}

#[test]
fn flashing_a_family_shows_never_verified_until_a_record_exists() {
    let family = Family::by_name("simflash").unwrap();
    assert_eq!(
        flash_status(&Verified::shipped(), &family, Some(ECU)),
        NEVER_VERIFIED
    );
    let record = r#"
function = "uds_flash"
[[records]]
family = "simflash"
adapter = "CANable 2.0"
date = "2027-03-04"
who = "a tester"
"#;
    let v = Verified::from_texts(&[("flash.toml", record)]).unwrap();
    assert_eq!(
        flash_status(&v, &family, Some(ECU)),
        "verified on family simflash with CANable 2.0 on 2027-03-04 by a tester"
    );
    let mut other = family.clone();
    other.family = "otherflash".into();
    assert_eq!(flash_status(&v, &other, Some(ECU)), NEVER_VERIFIED);
}

#[test]
fn the_shipped_family_matches_the_simulator_layout() {
    let family = Family::by_name("simflash").unwrap();
    let file = parse(shipped("flash").unwrap().text).unwrap();
    let cfg = file.module("engine").unwrap().flash.clone().unwrap();
    assert_eq!(family.start, cfg.start);
    assert_eq!(family.size, cfg.size);
    assert_eq!(family.session, cfg.session);
    assert_eq!(family.security_level, cfg.security.level);
    let key = family.simulator_key.clone().unwrap();
    assert_eq!(key.algorithm, cfg.security.algorithm);
    assert_eq!(key.constant, cfg.security.constant);
    let stock = can_net_sim::flash::stock_image(&cfg);
    calib::checksum::verify(&family.definition(), &stock).unwrap();
    calib::checksum::verify(&family.calibration().unwrap(), &stock).unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/flash/simflash.toml");
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        SHIPPED_FAMILIES[0].1
    );
}
