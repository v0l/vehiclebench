use std::path::Path;

pub const CAN_ARPHRD: u32 = 280;
pub const SYS_NET: &str = "/sys/class/net";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanIface {
    pub name: String,
    pub up: bool,
}

pub fn interfaces_in(root: &Path) -> Vec<CanIface> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<CanIface> = entries
        .flatten()
        .filter_map(|e| {
            let kind = std::fs::read_to_string(e.path().join("type")).ok()?;
            (kind.trim().parse::<u32>().ok()? == CAN_ARPHRD).then(|| CanIface {
                name: e.file_name().to_string_lossy().into_owned(),
                up: std::fs::read_to_string(e.path().join("operstate"))
                    .map(|s| matches!(s.trim(), "up" | "unknown"))
                    .unwrap_or(false),
            })
        })
        .collect();
    found.sort_by_key(|i| natural(&i.name));
    found
}

fn natural(name: &str) -> (String, u32) {
    let digits: String = name
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    (
        name.trim_end_matches(|c: char| c.is_ascii_digit())
            .to_string(),
        digits.parse().unwrap_or(0),
    )
}

pub fn list() -> Vec<CanIface> {
    if cfg!(any(target_os = "linux", target_os = "android")) {
        interfaces_in(Path::new(SYS_NET))
    } else {
        Vec::new()
    }
}

pub fn running_as_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .map(|s| is_root_status(&s))
        .unwrap_or(false)
}

pub fn is_root_status(status: &str) -> bool {
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_whitespace().nth(1))
        .is_some_and(|euid| euid == "0")
}

pub fn parse_bitrate(ip_details: &str) -> Option<u32> {
    let mut words = ip_details.split_whitespace();
    while let Some(w) = words.next() {
        if w == "bitrate" {
            return words.next()?.parse().ok();
        }
    }
    None
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn ip(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("ip")
        .args(args)
        .output()
        .map_err(|e| format!("could not run ip: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn configured_bitrate(name: &str) -> Option<u32> {
    ip(&["-details", "link", "show", name])
        .ok()
        .and_then(|t| parse_bitrate(&t))
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn configured_bitrate(_name: &str) -> Option<u32> {
    None
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn set_bitrate(name: &str, bitrate: u32) -> Result<(), String> {
    let rate = bitrate.to_string();
    ip(&["link", "set", name, "down"])?;
    ip(&["link", "set", name, "type", "can", "bitrate", &rate])?;
    ip(&["link", "set", name, "up"])?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn set_bitrate(_name: &str, _bitrate: u32) -> Result<(), String> {
    Err("this system has no SocketCAN".into())
}

pub fn may_set_bitrate() -> bool {
    cfg!(any(target_os = "linux", target_os = "android")) && running_as_root()
}

pub const HINT: &str = "No SocketCAN interface is up. It needs kernel CAN support and an interface brought up, such as sudo ip link add vcan0 type vcan then sudo ip link set up vcan0, or a CAN adapter with its driver loaded.";

pub const NO_BITRATE: &str = "This app may not set the bit rate here (it needs root), so it uses the interface as configured. Set it with ip link set IFACE type can bitrate 500000.";

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str, entries: &[(&str, &str, &str)]) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("vehiclebench-sys-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (iface, kind, state) in entries {
            let d = root.join(iface);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("type"), format!("{kind}\n")).unwrap();
            std::fs::write(d.join("operstate"), format!("{state}\n")).unwrap();
        }
        root
    }

    #[test]
    fn can_interfaces_are_read_by_type_280_in_natural_order() {
        let root = tree(
            "some",
            &[
                ("eth0", "1", "up"),
                ("can10", "280", "up"),
                ("can2", "280", "down"),
                ("vcan0", "280", "unknown"),
                ("slcan0", "280", "up"),
                ("lo", "772", "unknown"),
            ],
        );
        let names: Vec<String> = interfaces_in(&root).into_iter().map(|i| i.name).collect();
        assert_eq!(names, ["can2", "can10", "slcan0", "vcan0"]);
        assert!(
            !interfaces_in(&root)
                .iter()
                .find(|i| i.name == "can2")
                .unwrap()
                .up
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn no_can_interface_gives_an_empty_list() {
        let root = tree("none", &[("eth0", "1", "up")]);
        assert!(interfaces_in(&root).is_empty());
        assert!(interfaces_in(std::path::Path::new("/nonexistent-vehiclebench")).is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn root_and_bitrate_are_read_from_text() {
        assert!(is_root_status("Name:\tx\nUid:\t1000\t0\t0\t0\n"));
        assert!(!is_root_status("Uid:\t1000\t1000\t1000\t1000\n"));
        assert_eq!(
            parse_bitrate("can state ERROR-ACTIVE\n bitrate 500000 sample-point 0.875"),
            Some(500000)
        );
        assert_eq!(parse_bitrate("vcan"), None);
    }
}
