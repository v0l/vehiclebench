mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use vehiclebench_app::target::{Kind, Target};
use vehiclebench_app::ui::{App, Link, Saved, Tab};
use vehiclebench_app::worker::Timing;

const DESKTOP: egui::Vec2 = egui::vec2(1280.0, 800.0);
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

fn no_data_dir() {
    unsafe { std::env::set_var("VEHICLEBENCH_DIR", "") };
}

fn fast() -> Timing {
    Timing {
        answer_ms: 1000,
        search_ms: 3000,
        live_ms: 30,
        ble_scan_s: 1,
    }
}

struct Rig {
    h: Harness<'static, App>,
    size: egui::Vec2,
    slowest: Duration,
}

impl Rig {
    fn new(profile: &str, timing: Timing, size: egui::Vec2) -> Rig {
        no_data_dir();
        let saved = Saved {
            target: Target::sim(profile),
            timing,
            live: Vec::new(),
            scrub: true,
            alert_sounds: true,
        };
        let h = common::with_shared_device(Harness::builder())
            .with_size(size)
            .with_pixels_per_point(1.0)
            .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(saved));
        let mut rig = Rig {
            h,
            size,
            slowest: Duration::ZERO,
        };
        rig.frames(3);
        rig
    }

    fn frame(&mut self) {
        let start = Instant::now();
        self.h.step();
        self.slowest = self.slowest.max(start.elapsed());
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&App) -> bool) {
        let start = Instant::now();
        while !done(self.h.state()) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "timed out waiting for {what}; screen:\n{}",
                self.text()
            );
            self.frame();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frames(2);
    }

    fn texts(&self) -> Vec<(String, f32)> {
        self.h
            .output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()).right(),
                )),
                _ => None,
            })
            .collect()
    }

    fn text(&self) -> String {
        self.texts()
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn sees(&self, needle: &str) -> bool {
        self.text().contains(needle)
    }

    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.frames(2);
    }

    fn tab(&mut self, tab: Tab) {
        self.h.state_mut().tab = tab;
        self.frames(3);
    }

    fn connect(&mut self) {
        self.click("connect");
        self.until("the connect to finish", |a| {
            matches!(a.link, Link::Connected(_) | Link::Failed(_))
        });
    }

    fn overflow(&self) -> Option<(String, f32)> {
        self.texts()
            .into_iter()
            .filter(|(_, r)| *r > self.size.x + 1.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn shot(&mut self, name: &str) {
        self.frames(2);
        let img = self.h.render().expect("render");
        let dir = std::env::var_os("SCREENS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screens")
            });
        std::fs::create_dir_all(&dir).unwrap();
        img.save(dir.join(format!("{name}.png"))).unwrap();
    }
}

fn connected(profile: &str, size: egui::Vec2) -> Rig {
    let mut rig = Rig::new(profile, fast(), size);
    rig.connect();
    assert!(
        rig.h.state().connected().is_some(),
        "connect failed:\n{}",
        rig.text()
    );
    rig
}

#[test]
fn connect_with_no_car_answering_still_connects_and_says_why() {
    let mut rig = Rig::new("genuine", fast(), DESKTOP);
    rig.h.state_mut().target.sim_bus = "none".into();
    rig.connect();
    assert!(
        rig.h.state().connected().is_some(),
        "the app should stay connected to the adapter:\n{}",
        rig.text()
    );
    let problem = rig
        .h
        .state()
        .supported_problem
        .clone()
        .expect("the app says why nothing was read");
    assert!(problem.summary.contains("no car answered"), "{problem:?}");
}

#[test]
fn connect_to_the_simulator_shows_the_adapter() {
    let mut rig = connected("genuine", DESKTOP);
    assert!(rig.sees("ELM327 v2.1"), "{}", rig.text());
    assert!(rig.sees("No sign of a clone was found"), "{}", rig.text());
    assert!(rig.sees("ISO 15765-4 (CAN 11/500)"), "{}", rig.text());
    assert!(rig.sees("12.6V"), "{}", rig.text());
    rig.shot("connect-desktop");
}

#[test]
fn codes_show_stored_pending_and_permanent_with_their_meaning() {
    let mut rig = connected("genuine", DESKTOP);
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    let t = rig.text();
    for code in ["P0133", "P0420", "P0300"] {
        assert!(t.contains(code), "{code} missing:\n{t}");
    }
    assert!(
        t.contains("Bank 1 sensor 1 oxygen sensor: answers too slowly"),
        "{t}"
    );
    assert!(
        t.contains("Combustion: misfire on random or several cylinders"),
        "{t}"
    );
    assert_eq!(t.matches("P0420").count(), 2, "{t}");
    assert!(t.contains("Writes are off"), "{t}");
    let clear = rig.h.get_by_label("clear codes");
    assert!(
        clear.accesskit_node().is_disabled(),
        "clear must be disabled while writes are off"
    );
    rig.shot("codes-desktop");
}

#[test]
fn codes_show_the_make_pack_text_for_a_maker_code() {
    let mut w = vehiclebench_db::PackWriter::new();
    w.add("B1000", b"Airbag control unit internal").unwrap();
    vehiclebench_db::set_make_pack(vehiclebench_db::Pack::from_bytes(w.finish().unwrap()).unwrap());
    no_data_dir();
    let mut rig = connected("genuine", DESKTOP);
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    let t = rig.text();
    assert!(t.contains("B1000"), "{t}");
    assert!(t.contains("Airbag control unit internal"), "{t}");
    assert!(!t.contains("body, maker defined code"), "{t}");
    rig.shot("codes-make-pack");
}

fn codes_with_freeze(size: egui::Vec2, name: &str) {
    let mut rig = on_network("petrol", size);
    rig.connect();
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    let t = rig.text();
    for want in [
        "P0301",
        "FREEZE FRAME 0",
        "Engine speed",
        "1726 rpm",
        "85 C",
        "FREEZE FRAME 1",
        "2250 rpm",
        "21.18 %",
    ] {
        assert!(t.contains(want), "{want} missing:\n{t}");
    }
    let p0301 = t.find("P0301").unwrap();
    let frame0 = t.find("FREEZE FRAME 0").unwrap();
    let p0420 = t.find("P0420").unwrap();
    assert!(
        p0301 < frame0 && frame0 < p0420,
        "the frame sits under its code:\n{t}"
    );
    assert_eq!(rig.overflow(), None, "codes overflow {name}");
    rig.shot(&format!("codes-freeze-{name}"));
}

#[test]
fn codes_show_the_freeze_frame_under_each_stored_code_on_desktop() {
    codes_with_freeze(DESKTOP, "desktop");
}

#[test]
fn codes_show_the_freeze_frame_under_each_stored_code_on_a_phone() {
    codes_with_freeze(PHONE, "phone");
}

fn codes_with_and_without_a_description(size: egui::Vec2, name: &str) {
    let mut rig = on_network("ev", size);
    rig.connect();
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    let t = rig.text();
    for want in [
        "P0562",
        "Supply voltage: reading low",
        "P0A80",
        "powertrain, standard code: hybrid propulsion",
        "in our own words",
    ] {
        assert!(t.contains(want), "{want} missing:\n{t}");
    }
    assert_eq!(rig.overflow(), None, "codes overflow {name}");
    rig.shot(&format!("codes-described-{name}"));
}

#[test]
fn codes_show_a_description_or_the_summary_on_desktop() {
    codes_with_and_without_a_description(DESKTOP, "desktop");
}

#[test]
fn codes_show_a_description_or_the_summary_on_a_phone() {
    codes_with_and_without_a_description(PHONE, "phone");
}

fn readiness_journey(network: &str, size: egui::Vec2, name: &str) -> String {
    let mut rig = on_network(network, size);
    rig.connect();
    rig.tab(Tab::Readiness);
    rig.until("readiness", |a| a.readiness.is_some() && !a.readiness_busy);
    assert_eq!(rig.overflow(), None, "readiness overflows {name}");
    rig.shot(&format!("readiness-{network}-{name}"));
    rig.text()
}

#[test]
fn readiness_shows_mil_count_and_each_monitor_on_desktop() {
    let t = readiness_journey("petrol", DESKTOP, "desktop");
    for want in [
        "spark ignition",
        "on",
        "7 of 8",
        "evaporative system",
        "not complete",
        "THIS DRIVE CYCLE, PID 41",
        "Not on this car: heated catalyst, secondary air, A/C refrigerant.",
    ] {
        assert!(t.contains(want), "{want} missing:\n{t}");
    }
}

#[test]
fn readiness_of_a_compression_engine_on_a_phone() {
    let t = readiness_journey("car29", PHONE, "phone");
    for want in [
        "compression ignition",
        "7 of 9",
        "particulate filter",
        "NOx and SCR aftertreatment",
    ] {
        assert!(t.contains(want), "{want} missing:\n{t}");
    }
}

fn tests_journey(size: egui::Vec2, name: &str) {
    let mut rig = on_network("petrol", size);
    rig.connect();
    rig.tab(Tab::Tests);
    rig.until("tests", |a| a.tests.is_some() && !a.tests_busy);
    let t = rig.text();
    for want in [
        "mode 06, 2 of 6 outside their limits",
        "MID 01 TID 01",
        "O2 sensor bank 1 sensor 1, rich to lean threshold voltage",
        "450.058 mV",
        "min 400.038 max 599.996",
        "-12.5 C",
        "min -40 max 50",
        "FAIL",
        "pass",
    ] {
        assert!(t.contains(want), "{want} missing:\n{t}");
    }
    assert_eq!(rig.overflow(), None, "tests overflow {name}");
    rig.shot(&format!("tests-{name}"));
}

#[test]
fn tests_show_each_result_with_limits_on_desktop() {
    tests_journey(DESKTOP, "desktop");
}

#[test]
fn tests_show_each_result_with_limits_on_a_phone() {
    tests_journey(PHONE, "phone");
}

fn with_writes(profile: &str, accepts: bool, size: egui::Vec2) -> Rig {
    let mut rig = Rig::new(profile, fast(), size);
    rig.h.state_mut().target.sim_accepts_clear = accepts;
    rig.connect();
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    rig.tab(Tab::Settings);
    assert!(!rig.h.state().allow_writes);
    assert!(
        rig.sees("off: nothing is written to the car"),
        "{}",
        rig.text()
    );
    rig.click("Allow writes to the car");
    assert!(rig.h.state().allow_writes);
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    rig
}

fn send_disabled(rig: &Rig) -> bool {
    rig.h
        .get_by_label("send clear")
        .accesskit_node()
        .is_disabled()
}

fn type_ecu(rig: &mut Rig, text: &str) {
    let field = rig.h.get_by_label("control unit address");
    field.focus();
    rig.frames(1);
    rig.h
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    rig.frames(1);
    rig.h.get_by_label("control unit address").type_text(text);
    rig.frames(2);
}

fn clear_dialog_journey(size: egui::Vec2, name: &str) {
    let mut rig = with_writes("genuine", false, size);
    assert!(
        !rig.h
            .get_by_label("clear codes")
            .accesskit_node()
            .is_disabled(),
        "clear is live once writes are on"
    );
    rig.click("clear codes");
    assert!(rig.h.state().clear_dialog.is_some());
    let t = rig.text();
    assert!(t.contains("7E0 (answers as 7E8)"), "{t}");
    assert!(t.contains("freeze frame data"), "{t}");
    assert!(t.contains("readiness monitors are reset"), "{t}");
    assert!(t.contains("never verified on a real car"), "{t}");
    assert!(t.contains("Type 7E0 to confirm"), "{t}");
    assert!(send_disabled(&rig), "send must wait for the address");
    assert_eq!(rig.overflow(), None, "the dialog overflows {name}");
    rig.shot(&format!("clear-dialog-{name}"));
    rig.click("send clear");
    assert!(rig.h.state().clear_dialog.is_some());
    assert!(!rig.h.state().clearing);
    type_ecu(&mut rig, "7E1");
    assert!(rig.sees("that is not 7E0"), "{}", rig.text());
    assert!(send_disabled(&rig), "another address must not enable send");
    rig.click("send clear");
    assert!(!rig.h.state().clearing && rig.h.state().clear_report.is_none());
    type_ecu(&mut rig, "7E0");
    assert!(!send_disabled(&rig), "{}", rig.text());
    rig.shot(&format!("clear-dialog-typed-{name}"));
    rig.click("send clear");
    rig.until("the clear reply", |a| a.clear_report.is_some());
    let r = rig.h.state().clear_report.clone().unwrap();
    assert!(!r.done());
    assert_eq!(r.nrc(), Some(0x22));
    let t = rig.text();
    assert!(
        t.contains("Not done: 7E8 refused it with NRC 22 conditionsNotCorrect"),
        "{t}"
    );
    assert!(!t.contains("confirmed the clear"), "{t}");
    assert!(t.contains("P0133"), "{t}");
    assert_eq!(rig.overflow(), None, "the result overflows {name}");
    rig.shot(&format!("clear-refused-{name}"));
}

#[test]
fn clear_dialog_cannot_send_until_the_ecu_is_typed_on_desktop() {
    clear_dialog_journey(DESKTOP, "desktop");
}

#[test]
fn clear_dialog_cannot_send_until_the_ecu_is_typed_on_a_phone() {
    clear_dialog_journey(PHONE, "phone");
}

#[test]
fn clear_on_a_car_that_accepts_it_is_shown_from_the_reply_and_the_codes_go() {
    let mut rig = with_writes("genuine", true, DESKTOP);
    rig.click("clear codes");
    type_ecu(&mut rig, "7e0");
    rig.click("send clear");
    rig.until("the clear reply", |a| a.clear_report.is_some());
    assert!(rig.h.state().clear_report.as_ref().unwrap().done());
    rig.until("codes read again", |a| {
        a.codes.as_ref().is_some_and(|c| {
            c.stored
                .as_ref()
                .is_ok_and(|g| g.iter().all(|e| e.codes.is_empty()))
        }) && !a.codes_busy
    });
    let t = rig.text();
    assert!(
        t.contains("Control unit 7E0 confirmed the clear with the positive reply 44"),
        "{t}"
    );
    assert!(!t.contains("P0133"), "{t}");
    assert!(t.contains("P0420"), "the permanent code stays:\n{t}");
    rig.shot("clear-done-desktop");
}

#[test]
fn turning_writes_off_closes_the_dialog_and_refuses() {
    let mut rig = with_writes("genuine", true, DESKTOP);
    rig.click("clear codes");
    assert!(rig.h.state().clear_dialog.is_some());
    rig.h.state_mut().set_allow_writes(false);
    rig.frames(2);
    assert!(rig.h.state().clear_dialog.is_none());
    assert!(
        rig.h
            .get_by_label("clear codes")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn live_data_values_change_and_draw_a_chart() {
    let mut rig = connected("genuine", DESKTOP);
    rig.tab(Tab::Live);
    assert!(rig.sees("press start to read"), "{}", rig.text());
    rig.click("start");
    assert!(rig.h.state().live.running);
    rig.until("engine speed to change", |a| {
        a.live
            .history
            .get(&0x0C)
            .is_some_and(|h| h.len() >= 4 && h.iter().any(|v| *v != h[0]))
    });
    let first = rig.h.state().live.history[&0x0C][0];
    assert!(first >= 1726.0, "{first}");
    let t = rig.text();
    assert!(t.contains("RPM") || t.contains("rpm"), "{t}");
    assert!(t.contains("km/h") || t.contains("KM/H"), "{t}");
    rig.shot("live-desktop");
    rig.click("stop");
    rig.until("live to stop", |a| !a.live.running);
    assert!(
        rig.slowest < Duration::from_millis(500),
        "a frame took {:?}",
        rig.slowest
    );
}

#[test]
fn clone_profile_shows_the_clone_warning() {
    let mut rig = connected("clone", DESKTOP);
    let t = rig.text();
    assert!(t.contains("This adapter is probably a clone"), "{t}");
    assert!(t.contains("refuses AT@1"), "{t}");
    assert!(t.contains("refuses ATCTM1"), "{t}");
    assert!(t.contains("cut a long answer short"), "{t}");
    assert!(
        t.contains("CLONE ADAPTER") || t.contains("clone adapter"),
        "{t}"
    );
    rig.shot("clone-desktop");
}

#[test]
fn slow_profile_shows_a_timeout_without_freezing() {
    let timing = Timing {
        answer_ms: 100,
        search_ms: 3000,
        live_ms: 30,
        ble_scan_s: 1,
    };
    let mut rig = Rig::new("slow", timing, DESKTOP);
    rig.click("connect");
    assert!(matches!(rig.h.state().link, Link::Connecting(_)));
    let start = Instant::now();
    let mut frames_while_busy = 0;
    while matches!(rig.h.state().link, Link::Connecting(_))
        || rig.h.state().supported_problem.is_none()
    {
        assert!(start.elapsed() < Duration::from_secs(20), "{}", rig.text());
        rig.frame();
        frames_while_busy += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.frames(2);
    assert!(
        frames_while_busy > 20,
        "only {frames_while_busy} frames ran while connecting"
    );
    assert!(
        rig.slowest < Duration::from_millis(250),
        "a frame took {:?}",
        rig.slowest
    );
    let p = rig.h.state().supported_problem.clone().unwrap();
    assert!(
        p.summary.contains("No answer to 0100 within 100 ms"),
        "{}",
        p.summary
    );
    assert!(
        p.summary.contains("raise the answer timeout in settings"),
        "{}",
        p.summary
    );
    rig.h.get_by_label("disconnect").scroll_down();
    rig.frames(3);
    let t = rig.text();
    assert!(t.contains("No answer to 0100 within 100 ms"), "{t}");
    rig.shot("slow-desktop");
}

#[test]
fn unknown_device_gives_a_plain_message() {
    let mut rig = Rig::new("unknown", fast(), DESKTOP);
    rig.connect();
    let t = rig.text();
    assert!(t.contains("does not answer like an ELM327"), "{t}");
    assert!(t.contains("ATZ"), "{t}");
}

#[test]
fn vehicle_shows_vin_calibration_ids_and_cvns() {
    let mut rig = connected("genuine", DESKTOP);
    rig.tab(Tab::Vehicle);
    rig.until("vehicle info", |a| a.vehicle.is_some() && !a.vehicle_busy);
    let t = rig.text();
    assert!(t.contains("1D4GP00R55B123456"), "{t}");
    assert!(t.contains("SIMCAL0001") && t.contains("SIMCAL0002"), "{t}");
    assert!(t.contains("1234ABCD") && t.contains("0F1E2D3C"), "{t}");
    assert!(t.contains("Maker unknown"), "{t}");
    rig.shot("vehicle-desktop");
}

fn on_network(network: &str, size: egui::Vec2) -> Rig {
    no_data_dir();
    let saved = Saved {
        target: Target::sim_network(network),
        timing: fast(),
        live: Vec::new(),
        scrub: true,
        alert_sounds: true,
    };
    let h = common::with_shared_device(Harness::builder())
        .with_size(size)
        .with_pixels_per_point(1.0)
        .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(saved));
    let mut rig = Rig {
        h,
        size,
        slowest: Duration::ZERO,
    };
    rig.frames(3);
    rig
}

fn ev_scan(size: egui::Vec2, name: &str) {
    let mut rig = on_network("ev", size);
    let t = rig.text();
    assert!(t.contains("ev network"), "{t}");
    assert!(t.contains("a gateway joins the diagnostic bus"), "{t}");
    assert_eq!(rig.overflow(), None, "connect overflows {name}");
    rig.shot(&format!("network-connect-{name}"));
    rig.connect();
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    rig.tab(Tab::Vehicle);
    rig.until("the module scan", |a| {
        a.vehicle.is_some() && !a.vehicle_busy
    });
    let t = rig.text();
    assert!(t.contains("SIMEVCAR000000001"), "{t}");
    for (ecu, title) in [
        ("7E8", "vcu (engine)"),
        ("7EA", "inverter (other)"),
        ("7EB", "abs (abs)"),
        ("7EC", "bms (other)"),
        ("7ED", "charger (body)"),
    ] {
        assert!(t.contains(ecu) && t.contains(title), "{ecu} {title}:\n{t}");
    }
    assert!(t.contains("OBD-II and UDS") && t.contains("UDS"), "{t}");
    assert!(!t.contains("missing:"), "{t}");
    let modules = rig
        .h
        .state()
        .vehicle
        .as_ref()
        .unwrap()
        .modules
        .clone()
        .unwrap();
    assert_eq!(modules.len(), 5);
    rig.h.get_by_label("read vehicle").scroll_down();
    rig.frames(2);
    assert_eq!(rig.overflow(), None, "the vehicle view overflows {name}");
    rig.shot(&format!("network-vehicle-{name}"));
}

#[test]
fn a_scan_of_the_ev_network_lists_every_module_on_desktop() {
    ev_scan(DESKTOP, "desktop");
}

#[test]
fn a_scan_of_the_ev_network_lists_every_module_on_a_phone() {
    ev_scan(PHONE, "phone");
}

#[test]
fn a_module_that_does_not_answer_is_shown_missing() {
    let dir = std::env::temp_dir().join(format!("vehiclebench-app-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/sim/petrol.toml"
    ))
    .unwrap()
    .replace(
        "name = \"gearbox\"\n",
        "name = \"gearbox\"\nonline = false\n",
    );
    let path = dir.join("petrol-offline.toml");
    std::fs::write(&path, text).unwrap();
    let mut rig = on_network(&path.to_string_lossy(), PHONE);
    assert!(rig.sees("file petrol-offline.toml"), "{}", rig.text());
    rig.connect();
    rig.tab(Tab::Vehicle);
    rig.until("the module scan", |a| {
        a.vehicle.is_some() && !a.vehicle_busy
    });
    let t = rig.text();
    assert!(t.contains("engine (engine)"), "{t}");
    assert!(
        t.contains("missing: 7E9 gearbox (transmission) did not answer"),
        "{t}"
    );
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    let t = rig.text();
    assert!(t.contains("P0301") && !t.contains("P0700"), "{t}");
    rig.shot("network-missing-phone");
}

#[test]
fn the_file_picker_opens_from_connect_and_lists_network_files() {
    let mut rig = Rig::new("genuine", fast(), PHONE);
    rig.click("open file");
    rig.frames(3);
    assert!(rig.h.state().browsing(), "{}", rig.text());
    let t = rig.text();
    assert!(
        t.contains("OPEN A NETWORK FILE") || t.contains("open a network file"),
        "{t}"
    );
    assert!(t.contains("petrol.toml") || t.contains("sim/"), "{t}");
    rig.shot("network-file-picker-phone");
    rig.h.key_press(egui::Key::Escape);
    rig.frames(3);
    assert!(!rig.h.state().browsing());
}

fn on_j2534(size: egui::Vec2) -> Rig {
    no_data_dir();
    let saved = Saved {
        target: Target {
            kind: Kind::J2534,
            j2534: "sim".into(),
            ..Target::default()
        },
        timing: fast(),
        live: Vec::new(),
        scrub: true,
        alert_sounds: true,
    };
    let h = common::with_shared_device(Harness::builder())
        .with_size(size)
        .with_pixels_per_point(1.0)
        .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(saved));
    let mut rig = Rig {
        h,
        size,
        slowest: Duration::ZERO,
    };
    rig.frames(3);
    rig
}

static ONE_J2534: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_record_switch_says_it_does_not_cover_a_j2534_session() {
    let _one = ONE_J2534.lock().unwrap_or_else(|e| e.into_inner());
    wait_for_the_sim_device_to_close();
    let dir = scratch("j2534");
    let mut rig = on_j2534(DESKTOP);
    rig.h.state_mut().dir = dir.clone();
    rig.h.state_mut().set_record(true);
    rig.frames(3);
    assert!(
        rig.sees(vehiclebench_app::ui::J2534_NOT_RECORDED),
        "{}",
        rig.text()
    );
    rig.connect();
    assert!(matches!(rig.h.state().link, Link::Connected(_)));
    rig.until("everything read", settled);
    rig.h.state_mut().disconnect();
    rig.frames(5);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0) == 0,
        "a J2534 session must not write a log"
    );
    rig.shot("j2534-record-note-desktop");
    wait_for_the_sim_device_to_close();
}

fn wait_for_the_sim_device_to_close() {
    let path = j2534::simulator_library().expect("the simulator library is built");
    let lib = j2534::Library::load(path, "sim").expect("loads");
    let start = Instant::now();
    loop {
        match lib.open(None) {
            Ok(dev) => {
                drop(dev);
                return;
            }
            Err(e) if e.code_name() == Some("ERR_DEVICE_IN_USE") => {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "the J2534 simulator stayed open after disconnect"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("{e}"),
        }
    }
}

fn j2534_journey(size: egui::Vec2, name: &str) {
    let _one = ONE_J2534.lock().unwrap_or_else(|e| e.into_inner());
    wait_for_the_sim_device_to_close();
    let mut rig = on_j2534(size);
    let t = rig.text();
    assert!(t.contains("J2534 pass-thru"), "{t}");
    assert!(t.contains("sim (vehiclebench simulator)"), "{t}");
    assert!(
        t.contains("protocols: CAN, ISO15765, ISO9141, ISO14230"),
        "{t}"
    );
    assert_eq!(
        rig.overflow(),
        None,
        "the J2534 connect form overflows {name}"
    );
    rig.shot(&format!("j2534-connect-form-{name}"));
    rig.connect();
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    rig.h.get_by_label("disconnect").scroll_down();
    rig.frames(3);
    let t = rig.text();
    assert!(t.contains("J2534 sim (vehiclebench simulator)"), "{t}");
    assert!(t.contains("ISO 15765-4 (CAN 11/500) through J2534"), "{t}");
    assert!(t.contains("12.6V"), "{t}");
    if let Some(n) = rig.h.query_by_label_contains("no ELM327 clone checks") {
        n.scroll_to_me();
    }
    rig.frames(12);
    let t = rig.text();
    assert!(t.contains("no ELM327 clone checks"), "{t}");
    let checks = rig.h.state().connected().unwrap().adapter.checks.clone();
    assert!(
        checks
            .iter()
            .any(|c| c.name == "READ_VBATT" && c.detail == "12600 mV on pin 16"),
        "{checks:?}"
    );
    assert!(!t.contains("no clone sign"), "{t}");
    assert_eq!(
        rig.overflow(),
        None,
        "the J2534 adapter card overflows {name}"
    );
    rig.shot(&format!("j2534-connected-{name}"));
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    let t = rig.text();
    assert!(t.contains("P0301") && t.contains("P0700"), "{t}");
    assert_eq!(rig.overflow(), None, "the codes view overflows {name}");
    rig.shot(&format!("j2534-codes-{name}"));
    rig.tab(Tab::Vehicle);
    rig.until("vehicle", |a| a.vehicle.is_some() && !a.vehicle_busy);
    let t = rig.text();
    assert!(t.contains("SIMPETROL00000001"), "{t}");
    assert!(t.contains("7E8") && t.contains("7E9"), "{t}");
    rig.shot(&format!("j2534-vehicle-{name}"));
    rig.tab(Tab::Live);
    rig.click("start");
    rig.until("engine speed readings", |a| {
        a.live.history.get(&0x0C).is_some_and(|h| h.len() >= 2)
    });
    rig.click("stop");
    rig.tab(Tab::Connect);
    rig.click("disconnect");
    rig.until("disconnect", |a| matches!(a.link, Link::Idle));
}

#[test]
fn a_j2534_device_connects_and_reads_on_desktop() {
    j2534_journey(DESKTOP, "desktop");
}

#[test]
fn a_j2534_device_connects_and_reads_on_a_phone() {
    j2534_journey(PHONE, "phone");
}

#[test]
fn a_clear_over_j2534_is_done_from_the_ecus_reply() {
    let _one = ONE_J2534.lock().unwrap_or_else(|e| e.into_inner());
    wait_for_the_sim_device_to_close();
    let mut rig = on_j2534(DESKTOP);
    rig.h.state_mut().target.sim_accepts_clear = true;
    rig.connect();
    assert!(rig.h.state().connected().is_some(), "{}", rig.text());
    rig.tab(Tab::Settings);
    rig.click("Allow writes to the car");
    rig.tab(Tab::Codes);
    rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
    rig.click("clear codes");
    assert!(rig.h.state().clear_dialog.is_some(), "{}", rig.text());
    type_ecu(&mut rig, "7E0");
    rig.click("send clear");
    rig.until("the clear reply", |a| a.clear_report.is_some());
    let r = rig.h.state().clear_report.clone().unwrap();
    assert!(r.done(), "{}", r.text());
    rig.until("codes read again", |a| a.codes.is_some() && !a.codes_busy);
    let t = rig.text();
    assert!(!t.contains("P0301"), "{t}");
    assert!(t.contains("P0700"), "the gearbox keeps its code:\n{t}");
    rig.shot("j2534-cleared-desktop");
    rig.tab(Tab::Connect);
    rig.click("disconnect");
    rig.until("disconnect", |a| matches!(a.link, Link::Idle));
}

#[test]
fn a_missing_j2534_library_says_so_in_connect() {
    let mut rig = on_j2534(PHONE);
    rig.h.state_mut().target.j2534 = "/nonexistent/libpassthru.so".into();
    rig.frames(2);
    assert!(
        !rig.h.get_by_label("connect").accesskit_node().is_disabled(),
        "{}",
        rig.text()
    );
    rig.connect();
    let t = rig.text();
    assert!(
        t.contains("no J2534 library at /nonexistent/libpassthru.so"),
        "{t}"
    );
    assert_eq!(rig.overflow(), None, "the error overflows a phone");
    rig.shot("j2534-missing-phone");
}

#[test]
fn settings_page_shows_timeouts_and_writes_off() {
    let mut rig = Rig::new("genuine", fast(), DESKTOP);
    rig.tab(Tab::Settings);
    let t = rig.text();
    assert!(
        t.contains("ANSWER TIMEOUT") || t.contains("answer timeout"),
        "{t}"
    );
    assert!(t.contains("off: nothing is written to the car"), "{t}");
    assert!(t.contains("never verified on a real car"), "{t}");
    rig.shot("settings-desktop");
}

#[test]
fn settings_show_a_saved_value_that_is_not_in_the_list() {
    let mut rig = Rig::new("genuine", fast(), PHONE);
    rig.tab(Tab::Settings);
    let t = rig.text();
    assert!(t.contains("3000 ms"), "{t}");
    assert!(t.contains("30 ms"), "{t}");
    assert!(t.contains("1 s"), "{t}");
}

#[test]
fn every_view_fits_a_phone() {
    every_view_fits(PHONE, "phone");
}

#[test]
fn every_view_fits_a_wider_phone() {
    every_view_fits(egui::vec2(412.0, 900.0), "wide-phone");
}

fn every_view_fits(size: egui::Vec2, suffix: &str) {
    let mut rig = connected("clone", size);
    for (tab, name) in [
        (Tab::Connect, "connect"),
        (Tab::Modules, "modules"),
        (Tab::Battery, "battery"),
        (Tab::Logging, "logging"),
        (Tab::Tuning, "tuning"),
        (Tab::Coding, "coding"),
        (Tab::Codes, "codes"),
        (Tab::Readiness, "readiness"),
        (Tab::Tests, "tests"),
        (Tab::Live, "live"),
        (Tab::Flash, "flash"),
        (Tab::Log, "export"),
        (Tab::Vehicle, "vehicle"),
        (Tab::Settings, "settings"),
    ] {
        rig.tab(tab);
        if tab == Tab::Codes {
            rig.until("codes", |a| a.codes.is_some() && !a.codes_busy);
        }
        if tab == Tab::Readiness {
            rig.until("readiness", |a| a.readiness.is_some() && !a.readiness_busy);
        }
        if tab == Tab::Tests {
            rig.until("tests", |a| a.tests.is_some() && !a.tests_busy);
        }
        if tab == Tab::Vehicle {
            rig.until("vehicle", |a| a.vehicle.is_some() && !a.vehicle_busy);
            assert!(
                rig.sees("clones often cut long answers short"),
                "{}",
                rig.text()
            );
        }
        if tab == Tab::Live {
            rig.click("start");
            rig.until("two readings", |a| {
                a.live.history.get(&0x0C).is_some_and(|h| h.len() >= 3)
            });
        }
        assert_eq!(rig.overflow(), None, "{name} overflows the phone width");
        rig.shot(&format!("{name}-{suffix}"));
        if tab == Tab::Live {
            rig.click("stop");
        }
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vehiclebench-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn settled(a: &App) -> bool {
    a.codes.is_some()
        && !a.codes_busy
        && a.vehicle.is_some()
        && !a.vehicle_busy
        && a.readiness.is_some()
        && !a.readiness_busy
        && a.tests.is_some()
        && !a.tests_busy
}

fn recorded(rig: &mut Rig, dir: &std::path::Path, scrub: bool) -> (PathBuf, Vec<f32>) {
    {
        let app = rig.h.state_mut();
        app.dir = dir.to_path_buf();
        app.scrub = scrub;
        app.set_record(true);
    }
    rig.connect();
    rig.until("everything read", settled);
    rig.tab(Tab::Live);
    rig.click("start");
    rig.until("four readings", |a| {
        a.live.history.get(&0x0C).is_some_and(|h| h.len() >= 4)
    });
    rig.click("stop");
    rig.until("live to stop", |a| !a.live.running);
    let live = rig.h.state().live.history[&0x0C][..3].to_vec();
    rig.h.state_mut().set_record(false);
    rig.until("the recording to be saved", |a| a.saved_note.is_some());
    let (path, lines) = rig
        .h
        .state()
        .saved_note
        .clone()
        .unwrap()
        .expect("recording saved");
    assert!(lines > 20, "{lines}");
    (path, live)
}

fn code_list(a: &App) -> Vec<String> {
    let c = a.codes.as_ref().unwrap();
    let mut out = Vec::new();
    for list in [&c.stored, &c.pending, &c.permanent] {
        for g in list.as_ref().unwrap() {
            for d in &g.codes {
                out.push(d.to_string());
            }
        }
    }
    out
}

#[test]
fn a_recording_made_in_the_app_replays_to_the_same_codes_and_values() {
    let dir = scratch("replay");
    let mut rig = Rig::new("genuine", fast(), DESKTOP);
    let (path, live) = recorded(&mut rig, &dir, true);
    let original = code_list(rig.h.state());
    assert!(original.iter().any(|c| c == "P0420"), "{original:?}");

    let mut replay = Rig::new("genuine", fast(), DESKTOP);
    {
        let t = &mut replay.h.state_mut().target;
        t.kind = vehiclebench_app::target::Kind::Replay;
        t.replay_path = path.display().to_string();
    }
    replay.h.state_mut().connect();
    replay.until("the connect to finish", |a| {
        matches!(a.link, Link::Connected(_) | Link::Failed(_))
    });
    assert!(
        matches!(replay.h.state().link, Link::Connected(_)),
        "{}",
        replay.text()
    );
    replay.until("everything read", settled);
    assert_eq!(code_list(replay.h.state()), original);
    replay.tab(Tab::Live);
    replay.click("start");
    replay.until("three readings", |a| {
        a.live.history.get(&0x0C).is_some_and(|h| h.len() >= 3)
    });
    assert_eq!(replay.h.state().live.history[&0x0C][..3], live[..]);
    replay.shot("replay-desktop");
}

#[test]
fn the_scrub_is_on_by_default_and_a_saved_recording_has_no_vin() {
    let dir = scratch("scrub");
    let mut rig = Rig::new("genuine", fast(), DESKTOP);
    assert!(Saved::default().scrub);
    assert!(App::new(Saved::default()).scrub);
    assert!(rig.h.state().scrub);
    let (path, _) = recorded(&mut rig, &dir, true);
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("scrubbed"), "{text}");
    assert!(!text.contains("314434"), "{text}");
    assert!(!text.contains("1D4GP"), "{text}");
}

#[test]
fn turning_the_scrub_off_keeps_the_vin() {
    let dir = scratch("keep");
    let mut rig = Rig::new("genuine", fast(), DESKTOP);
    let (path, _) = recorded(&mut rig, &dir, false);
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("314434"), "{text}");
    assert!(!text.contains("scrubbed"), "{text}");
}

#[test]
fn the_recording_view_in_settings_fits_both_sizes() {
    for (size, name) in [(DESKTOP, "desktop"), (PHONE, "phone")] {
        let mut rig = Rig::new("genuine", fast(), size);
        rig.h.state_mut().set_record(true);
        rig.tab(Tab::Settings);
        assert!(rig.sees("scrub VINs and serial numbers"), "{}", rig.text());
        assert_eq!(rig.overflow(), None, "{name}");
        rig.shot(&format!("settings-record-{name}"));
    }
}

#[test]
fn the_connect_page_opens_a_recording_with_the_picker() {
    let mut rig = Rig::new("genuine", fast(), PHONE);
    rig.h.state_mut().target.kind = vehiclebench_app::target::Kind::Replay;
    rig.frames(3);
    rig.click("open a recording");
    rig.frames(3);
    assert!(rig.h.state().browsing(), "{}", rig.text());
    rig.shot("recording-picker-phone");
}

fn live_export(size: egui::Vec2, name: &str) {
    let dir = scratch(name);
    let mut rig = connected("genuine", size);
    rig.tab(Tab::Live);
    rig.click("start");
    rig.until("readings", |a| a.samples.len() >= 3);
    rig.click("stop");
    rig.until("live to stop", |a| !a.live.running);
    rig.tab(Tab::Log);
    rig.h.state_mut().export_csv(&dir);
    let path = rig
        .h
        .state()
        .export_note
        .clone()
        .unwrap()
        .expect("csv written");
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines();
    assert_eq!(
        lines.next().unwrap(),
        "timestamp,Engine coolant temperature (C),Engine speed (rpm),Vehicle speed (km/h)"
    );
    let rows: Vec<&str> = lines.collect();
    assert!(rows.len() >= 3, "{text}");
    for r in rows {
        let cells: Vec<&str> = r.split(',').collect();
        assert_eq!(cells.len(), 4, "{r}");
        assert!(
            cells[0].len() == 24 && cells[0].ends_with('Z') && cells[0].contains('T'),
            "{r}"
        );
        assert!(cells[1..].iter().all(|c| c.parse::<f64>().is_ok()), "{r}");
    }
    assert_eq!(rig.overflow(), None, "{name}");
    rig.shot(&format!("live-export-{name}"));
}

#[test]
fn live_data_exports_csv_with_units_and_timestamps_on_desktop() {
    live_export(DESKTOP, "desktop");
}

#[test]
fn live_data_exports_csv_with_units_and_timestamps_on_a_phone() {
    live_export(PHONE, "phone");
}

#[test]
fn the_export_button_opens_the_folder_browser() {
    let mut rig = connected("genuine", DESKTOP);
    rig.tab(Tab::Live);
    rig.click("start");
    rig.until("readings", |a| a.samples.len() >= 2);
    rig.click("stop");
    rig.until("live to stop", |a| !a.live.running);
    rig.tab(Tab::Log);
    rig.click("export csv");
    rig.frames(3);
    assert!(rig.h.state().browsing());
}

fn trip(size: egui::Vec2, name: &str) {
    let dir = scratch(name);
    let mut rig = connected("genuine", size);
    rig.h.state_mut().dir = dir.clone();
    rig.h.state_mut().trip_ms = 100;
    rig.tab(Tab::Log);
    rig.click("start trip");
    rig.until("trip rows", |a| {
        a.trip.as_ref().is_some_and(|t| t.rows >= 3)
    });
    let t = rig.text();
    assert!(t.contains("rows") && t.contains("00:00:"), "{t}");
    assert!(t.contains(" B") || t.contains("kB"), "{t}");
    assert_eq!(rig.overflow(), None, "{name}");
    rig.shot(&format!("trip-{name}"));
    let before = rig.h.state().trip.as_ref().unwrap().rows;
    rig.click("stop trip");
    assert!(rig.h.state().trip.is_none());
    let path = rig.h.state().trip_note.clone().unwrap().expect("saved");
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.lines().count() > before, "{text}");
    assert!(text.starts_with("timestamp,Engine"), "{text}");
}

#[test]
fn a_trip_log_shows_rows_duration_and_size_while_running_on_desktop() {
    trip(DESKTOP, "desktop");
}

#[test]
fn a_trip_log_shows_rows_duration_and_size_while_running_on_a_phone() {
    trip(PHONE, "phone");
}
