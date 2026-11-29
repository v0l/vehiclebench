use crate::ui::{App, Saved};

const KEY: &str = "diagbench";

pub struct Shell(pub App, Demo);

#[derive(Default)]
struct Demo {
    on: bool,
    stage: u8,
}

impl Demo {
    fn step(&mut self, app: &mut App) {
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
    if let Ok(profile) = std::env::var("DIAGBENCH_SIM") {
        saved.target = crate::target::Target::sim(&profile);
    }
    if let Ok(addr) = std::env::var("DIAGBENCH_WIFI") {
        let (host, port) = addr.rsplit_once(':').unwrap_or((addr.as_str(), "35000"));
        saved.target.kind = crate::target::Kind::Wifi;
        saved.target.wifi_host = host.to_string();
        saved.target.wifi_port = port.to_string();
    }
    if let Ok(device) = std::env::var("DIAGBENCH_J2534") {
        saved.target.kind = crate::target::Kind::J2534;
        saved.target.j2534 = device;
    }
    if let Ok(port) = std::env::var("DIAGBENCH_XTOOL") {
        saved.target.kind = crate::target::Kind::Xtool;
        saved.target.xtool = port;
    }
    if let Ok(path) = std::env::var("DIAGBENCH_REPLAY") {
        saved.target.kind = crate::target::Kind::Replay;
        saved.target.replay_path = path;
    }
    saved
}

pub fn run() -> eframe::Result<()> {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 800.0])
        .with_min_inner_size([360.0, 480.0])
        .with_title("diagbench")
        .with_app_id("diagbench");
    eframe::run_native(
        "diagbench",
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
            app.live_on_connect = std::env::var_os("DIAGBENCH_LIVE").is_some();
            if let Some(dir) = std::env::var_os("DIAGBENCH_DIR") {
                app.dir = dir.into();
            }
            if std::env::var_os("DIAGBENCH_RECORD").is_some() {
                app.set_record(true);
            }
            let demo = Demo {
                on: std::env::var_os("DIAGBENCH_DEMO").is_some(),
                stage: 0,
            };
            if std::env::var_os("DIAGBENCH_CONNECT").is_some() {
                app.connect();
            }
            if let Ok(tab) = std::env::var("DIAGBENCH_TAB")
                && let Some((t, _)) = crate::ui::TABS.iter().find(|(_, l)| *l == tab)
            {
                app.tab = *t;
            }
            Ok(Box::new(Shell(app, demo)))
        }),
    )
}
