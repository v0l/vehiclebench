use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const OLD_NAME: &str = "diagbench";
pub const NAME: &str = "vehiclebench";

fn old_env_name(name: &str) -> Option<String> {
    name.strip_prefix("VEHICLEBENCH_")
        .map(|rest| format!("DIAGBENCH_{rest}"))
}

pub fn env_var_os(name: &str) -> Option<OsString> {
    std::env::var_os(name).or_else(|| old_env_name(name).and_then(std::env::var_os))
}

pub fn env_var(name: &str) -> Option<String> {
    env_var_os(name).and_then(|v| v.into_string().ok())
}

pub fn move_old_dir(old: &Path, new: &Path) -> io::Result<bool> {
    if !old.is_dir() || new.exists() {
        return Ok(false);
    }
    if let Some(parent) = new.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(old, new)?;
    Ok(true)
}

pub fn data_dir_in(home: &Path) -> PathBuf {
    let new = home.join(NAME);
    let _ = move_old_dir(&home.join(OLD_NAME), &new);
    new
}

pub fn data_base(
    appdata: Option<OsString>,
    home: Option<OsString>,
    windows: bool,
) -> Option<PathBuf> {
    if windows {
        appdata.map(PathBuf::from)
    } else {
        home.map(PathBuf::from)
    }
}

pub fn data_base_here() -> Option<PathBuf> {
    data_base(
        std::env::var_os("APPDATA"),
        std::env::var_os("HOME"),
        cfg!(windows),
    )
    .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
}

pub fn eframe_base(
    appdata: Option<OsString>,
    xdg: Option<OsString>,
    home: Option<OsString>,
    windows: bool,
) -> Option<PathBuf> {
    if windows {
        return appdata.map(PathBuf::from);
    }
    xdg.map(PathBuf::from)
        .or_else(|| home.map(|h| PathBuf::from(h).join(".local/share")))
}

pub fn migrate_eframe_storage() {
    let base = eframe_base(
        std::env::var_os("APPDATA"),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
        cfg!(windows),
    );
    if let Some(base) = base {
        let _ = move_old_dir(&base.join(OLD_NAME), &base.join(NAME));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::target::{Kind, Target};
    use crate::ui::Saved;

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("vehiclebench-legacy-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn windows_keeps_data_under_appdata_and_linux_under_home() {
        let appdata = Some(OsString::from(r"C:\Users\k\AppData\Roaming"));
        let home = Some(OsString::from("/home/k"));
        assert_eq!(
            data_base(appdata.clone(), home.clone(), true),
            Some(PathBuf::from(r"C:\Users\k\AppData\Roaming"))
        );
        assert_eq!(
            data_base(appdata.clone(), home.clone(), false),
            Some(PathBuf::from("/home/k"))
        );
        assert_eq!(
            eframe_base(appdata.clone(), None, home.clone(), true),
            Some(PathBuf::from(r"C:\Users\k\AppData\Roaming"))
        );
        assert_eq!(
            eframe_base(appdata, None, home, false),
            Some(PathBuf::from("/home/k/.local/share"))
        );
    }

    #[test]
    fn old_appdata_folder_moves_to_the_new_name() {
        let roaming = temp("roaming");
        let mut old = Store::in_dir(&roaming.join(OLD_NAME));
        let saved = Saved {
            target: Target {
                kind: Kind::J2534,
                j2534: "OpenPort 2.0".into(),
                ..Target::default()
            },
            ..Saved::default()
        };
        old.keep(&saved).unwrap();
        fs::create_dir_all(roaming.join(OLD_NAME).join("data")).unwrap();
        fs::write(roaming.join(OLD_NAME).join("data").join("app.ron"), "x").unwrap();
        let base = eframe_base(Some(roaming.clone().into()), None, None, true).unwrap();
        assert!(move_old_dir(&base.join(OLD_NAME), &base.join(NAME)).unwrap());
        assert!(roaming.join(NAME).join("data").join("app.ron").exists());
        assert_eq!(Store::in_dir(&data_dir_in(&base)).load(), saved);
    }

    #[test]
    fn old_settings_file_is_picked_up_after_the_move() {
        let home = temp("move");
        let mut old = Store::in_dir(&home.join(OLD_NAME));
        let saved = Saved {
            target: Target {
                kind: Kind::Wifi,
                wifi_host: "10.1.2.3".into(),
                ..Target::default()
            },
            ..Saved::default()
        };
        old.keep(&saved).unwrap();

        let dir = data_dir_in(&home);
        assert_eq!(dir, home.join(NAME));
        assert!(!home.join(OLD_NAME).exists());
        assert_eq!(Store::in_dir(&dir).load(), saved);
    }

    #[test]
    fn existing_new_dir_is_left_alone() {
        let home = temp("keep");
        fs::create_dir_all(home.join(OLD_NAME)).unwrap();
        fs::create_dir_all(home.join(NAME)).unwrap();
        fs::write(home.join(OLD_NAME).join("a"), "x").unwrap();
        data_dir_in(&home);
        assert!(home.join(OLD_NAME).join("a").exists());
    }

    #[test]
    fn old_env_name_is_read_when_new_is_unset() {
        unsafe {
            std::env::set_var("DIAGBENCH_LEGACY_TEST", "old");
            std::env::remove_var("VEHICLEBENCH_LEGACY_TEST");
        }
        assert_eq!(env_var("VEHICLEBENCH_LEGACY_TEST").as_deref(), Some("old"));
        unsafe { std::env::set_var("VEHICLEBENCH_LEGACY_TEST", "new") };
        assert_eq!(env_var("VEHICLEBENCH_LEGACY_TEST").as_deref(), Some("new"));
        unsafe {
            std::env::remove_var("DIAGBENCH_LEGACY_TEST");
            std::env::remove_var("VEHICLEBENCH_LEGACY_TEST");
        }
    }
}
