use crate::ui::{App, Saved};

const KEY: &str = "vehiclebench";

pub struct Shell(pub App, Demo);

#[derive(Default)]
struct Demo {
    on: bool,
    stage: u8,
    coding: bool,
}

impl Demo {
    fn step(&mut self, app: &mut App) {
        if self.coding && app.connected().is_some() && !app.coding.busy {
            self.coding = false;
            app.read_coding();
        }
        if !self.on {
            return;
        }
        if self.stage == 0 && app.connected().is_some() && app.live.running {
            app.start_trip();
            self.stage = 1;
        }
        if self.stage == 1 && app.samples.len() >= 6 {
            let dir = app.dir.clone();
            app.export_csv(&dir);
            app.stop_trip();
            app.set_record(false);
            self.stage = 2;
        }
    }
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.show(ui);
        self.1.step(&mut self.0);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, KEY, &self.0.saved());
    }
}

fn from_env(mut saved: Saved) -> Saved {
    if let Some(profile) = crate::legacy::env_var("VEHICLEBENCH_SIM") {
        saved.target = crate::target::Target::sim(&profile);
    }
    if let Some(addr) = crate::legacy::env_var("VEHICLEBENCH_WIFI") {
        let (host, port) = addr.rsplit_once(':').unwrap_or((addr.as_str(), "35000"));
        saved.target.kind = crate::target::Kind::Wifi;
        saved.target.wifi_host = host.to_string();
        saved.target.wifi_port = port.to_string();
    }
    if let Some(device) = crate::legacy::env_var("VEHICLEBENCH_J2534") {
        saved.target.kind = crate::target::Kind::J2534;
        saved.target.j2534 = device;
    }
    if let Some(port) = crate::legacy::env_var("VEHICLEBENCH_XTOOL") {
        saved.target.kind = crate::target::Kind::Xtool;
        saved.target.xtool = port;
    }
    if let Some(addr) = crate::legacy::env_var("VEHICLEBENCH_DOIP") {
        saved.target.kind = crate::target::Kind::Doip;
        saved.target.doip = addr;
    }
    if let Some(path) = crate::legacy::env_var("VEHICLEBENCH_REPLAY") {
        saved.target.kind = crate::target::Kind::Replay;
        saved.target.replay_path = path;
    }
    saved
}

pub fn run() -> eframe::Result<()> {
    crate::legacy::migrate_eframe_storage();
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 800.0])
        .with_min_inner_size([360.0, 480.0])
        .with_title("vehiclebench")
        .with_app_id("vehiclebench");
    eframe::run_native(
        "vehiclebench",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| {
            let saved = cc
                .storage
                .and_then(|s| eframe::get_value::<Saved>(s, KEY))
                .unwrap_or_default();
            let mut app = App::new(from_env(saved));
            app.live_on_connect = crate::legacy::env_var_os("VEHICLEBENCH_LIVE").is_some();
            if let Some(dir) = crate::legacy::env_var_os("VEHICLEBENCH_DIR") {
                app.dir = dir.into();
            }
            if crate::legacy::env_var_os("VEHICLEBENCH_RECORD").is_some() {
                app.set_record(true);
            }
            let demo = Demo {
                on: crate::legacy::env_var_os("VEHICLEBENCH_DEMO").is_some(),
                stage: 0,
                coding: crate::legacy::env_var("VEHICLEBENCH_CODING").as_deref() == Some("read"),
            };
            if crate::legacy::env_var_os("VEHICLEBENCH_CONNECT").is_some() {
                app.connect();
            }
            if let Some(tab) = crate::legacy::env_var("VEHICLEBENCH_TAB")
                && let Some((t, _)) = crate::ui::TABS.iter().find(|(_, l)| *l == tab)
            {
                app.tab = *t;
            }
            if crate::legacy::env_var("VEHICLEBENCH_TUNING").as_deref() == Some("practice") {
                app.tuning.practice();
            }
            Ok(Box::new(Shell(app, demo)))
        }),
    )
}
