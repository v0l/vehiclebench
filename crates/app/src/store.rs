use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::ui::Saved;

pub const FILE: &str = "settings.toml";

pub struct Store {
    path: PathBuf,
    last: Option<Saved>,
}

impl Store {
    pub fn in_dir(dir: &Path) -> Self {
        Store {
            path: dir.join(FILE),
            last: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&mut self) -> Saved {
        let saved = fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| toml::from_str::<Saved>(&t).ok())
            .unwrap_or_default();
        self.last = Some(saved.clone());
        saved
    }

    pub fn keep(&mut self, saved: &Saved) -> io::Result<bool> {
        if self.last.as_ref() == Some(saved) {
            return Ok(false);
        }
        let text = toml::to_string(saved).map_err(io::Error::other)?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("toml.new");
        fs::write(&tmp, text)?;
        fs::rename(&tmp, &self.path)?;
        self.last = Some(saved.clone());
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{Kind, Target};

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("vehiclebench-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn settings_are_kept_and_read_back() {
        let d = dir("round");
        let mut s = Store::in_dir(&d);
        assert_eq!(s.load(), Saved::default());
        let mut saved = Saved::default();
        saved.target.kind = Kind::Bluetooth;
        saved.target.bluetooth = "AA:BB:CC:DD:EE:FF".into();
        saved.target.bluetooth_name = "OBDII".into();
        saved.timing.answer_ms = 5000;
        saved.live = vec![0x0C, 0x0D];
        assert!(s.keep(&saved).unwrap());
        assert!(!s.keep(&saved).unwrap());
        let mut again = Store::in_dir(&d);
        assert_eq!(again.load(), saved);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_j2534_device_is_kept_and_read_back() {
        let d = dir("j2534");
        let mut s = Store::in_dir(&d);
        let mut saved = Saved::default();
        saved.target.kind = Kind::J2534;
        saved.target.j2534 = "OpenPort 2.0".into();
        assert!(s.keep(&saved).unwrap());
        let text = fs::read_to_string(d.join(FILE)).unwrap();
        assert!(text.contains("j2534 = \"OpenPort 2.0\""), "{text}");
        assert_eq!(Store::in_dir(&d).load(), saved);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn an_old_file_with_ble_and_xtool_targets_loads_and_maps() {
        let d = dir("migrate");
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join(FILE),
            "[target]\nkind = \"Ble\"\nble = \"vLinker\"\n",
        )
        .unwrap();
        let t = Store::in_dir(&d).load().target;
        assert_eq!(t.kind, Kind::Ble);
        let m = t.migrated();
        assert_eq!(m.kind, Kind::Bluetooth);
        assert_eq!(m.bluetooth, "vLinker");
        assert_eq!(m.bt_carrier, crate::target::BtCarrier::Ble);
        fs::write(
            d.join(FILE),
            "[target]\nkind = \"Xtool\"\nxtool = \"AA:BB:CC:DD:EE:30\"\nxtool_name = \"A30M-0042\"\n",
        )
        .unwrap();
        let m = Store::in_dir(&d).load().target.migrated();
        assert_eq!(m.kind, Kind::Bluetooth);
        assert_eq!(m.bluetooth, "AA:BB:CC:DD:EE:30");
        assert_eq!(m.bluetooth_name, "A30M-0042");
        assert_eq!(m.protocol, crate::target::Protocol::Xtool);
        fs::write(
            d.join(FILE),
            "[target]\nkind = \"Xtool\"\nxtool = \"/dev/rfcomm0\"\n",
        )
        .unwrap();
        let m = Store::in_dir(&d).load().target.migrated();
        assert_eq!(m.kind, Kind::Serial);
        assert_eq!(m.serial_path, "/dev/rfcomm0");
        fs::write(
            d.join(FILE),
            "[target]\nkind = \"GsUsb\"\ncan_bitrate = 250000\n",
        )
        .unwrap();
        let m = Store::in_dir(&d).load().target.migrated();
        assert_eq!(m.kind, Kind::Can);
        assert_eq!(m.can_via, crate::target::CanVia::GsUsb);
        assert_eq!(m.can_bitrate, 250000);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_damaged_or_old_file_falls_back_to_defaults() {
        let d = dir("old");
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join(FILE),
            "live = [12]\n[target]\nkind = \"Wifi\"\nwifi_host = \"10.0.0.1\"\n",
        )
        .unwrap();
        let old = Store::in_dir(&d).load();
        assert_eq!(old.target.kind, Kind::Wifi);
        assert_eq!(old.target.wifi_host, "10.0.0.1");
        assert_eq!(old.target.usb, Target::default().usb);
        assert_eq!(old.target.j2534, "");
        assert_eq!(old.live, vec![12]);
        fs::write(d.join(FILE), "this is not toml [").unwrap();
        assert_eq!(Store::in_dir(&d).load(), Saved::default());
        fs::remove_dir_all(&d).ok();
    }
}
