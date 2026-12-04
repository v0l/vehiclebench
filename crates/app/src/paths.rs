use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const NAME: &str = "vehiclebench";

pub fn env_var_os(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

pub fn env_var(name: &str) -> Option<String> {
    env_var_os(name).and_then(|v| v.into_string().ok())
}

pub fn data_dir_in(home: &Path) -> PathBuf {
    home.join(NAME)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::target::{Kind, Target};
    use crate::ui::Saved;

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("vehiclebench-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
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
            data_base(appdata, home, false),
            Some(PathBuf::from("/home/k"))
        );
    }

    #[test]
    fn settings_live_under_the_vehiclebench_folder_only() {
        let home = temp("settings");
        let saved = Saved {
            target: Target {
                kind: Kind::Wifi,
                wifi_host: "10.1.2.3".into(),
                ..Target::default()
            },
            ..Saved::default()
        };
        let old_folder = home.join(concat!("diag", "bench"));
        Store::in_dir(&old_folder).keep(&saved).unwrap();
        let dir = data_dir_in(&home);
        assert_eq!(dir, home.join("vehiclebench"));
        assert!(old_folder.exists());
        assert_eq!(Store::in_dir(&dir).load(), Saved::default());
        Store::in_dir(&dir).keep(&saved).unwrap();
        assert_eq!(Store::in_dir(&data_dir_in(&home)).load(), saved);
    }

    #[test]
    fn only_the_vehiclebench_variable_is_read() {
        let old = concat!("DIAG", "BENCH_PATHS_TEST");
        unsafe {
            std::env::set_var(old, "old");
            std::env::remove_var("VEHICLEBENCH_PATHS_TEST");
        }
        assert_eq!(env_var("VEHICLEBENCH_PATHS_TEST"), None);
        unsafe { std::env::set_var("VEHICLEBENCH_PATHS_TEST", "new") };
        assert_eq!(env_var("VEHICLEBENCH_PATHS_TEST").as_deref(), Some("new"));
        unsafe {
            std::env::remove_var(old);
            std::env::remove_var("VEHICLEBENCH_PATHS_TEST");
        }
    }
}
