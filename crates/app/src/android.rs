use crate::store::Store;
use crate::target::Kind;
use crate::ui::{App, TABS};

struct Shell(App);

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.show(ui);
    }
}

fn from_extras(app: &mut App) {
    let extra = link::android::extra;
    if let Some(kind) = match extra("link").as_str() {
        "sim" => Some(Kind::Sim),
        "wifi" => Some(Kind::Wifi),
        "bluetooth" => Some(Kind::Bluetooth),
        "ble" => Some(Kind::Ble),
        "usb" => Some(Kind::Usb),
        "xtool" => Some(Kind::Xtool),
        "slcan" => Some(Kind::Slcan),
        "gsusb" => Some(Kind::GsUsb),
        "can" => Some(Kind::Can),
        "serial" => Some(Kind::Serial),
        _ => None,
    } {
        app.target.kind = kind;
    }
    let wifi = extra("wifi");
    if let Some((host, port)) = wifi.rsplit_once(':') {
        app.target.wifi_host = host.into();
        app.target.wifi_port = port.into();
    }
    for (key, slot) in [
        ("bluetooth", &mut app.target.bluetooth),
        ("ble", &mut app.target.ble),
        ("usb", &mut app.target.usb),
        ("xtool", &mut app.target.xtool),
        ("sim", &mut app.target.sim_profile),
        ("network", &mut app.target.sim_network),
    ] {
        let v = extra(key);
        if !v.is_empty() {
            *slot = v;
        }
    }
    let tab = extra("tab");
    if let Some((t, _)) = TABS.iter().find(|(_, l)| *l == tab) {
        app.tab = *t;
    }
    app.scan_on_connect = extra("scan") == "1";
    if extra("tuning") == "practice" {
        app.tuning.practice();
    }
    if extra("connect") == "1" {
        app.connect();
    }
}

#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    link::android::set_activity(app.activity_as_ptr());
    datalog::set_tone_player(|_, ms| link::android::tone(ms));
    let dir = app
        .internal_data_path()
        .unwrap_or_else(|| std::path::PathBuf::from("/data/local/tmp"));
    let opts = eframe::NativeOptions {
        android_app: Some(app),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let _ = eframe::run_native(
        "vehiclebench",
        opts,
        Box::new(move |_cc| {
            let mut store = Store::in_dir(&dir);
            let saved = store.load();
            log::info!("settings in {}", store.path().display());
            let mut app = App::new(saved).with_store(store);
            from_extras(&mut app);
            Ok(Box::new(Shell(app)))
        }),
    );
}
