#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BluetoothState {
    #[default]
    NoAdapter,
    Denied,
    Off,
    Ready,
}

impl BluetoothState {
    pub fn from_code(code: &str) -> Self {
        match code.trim() {
            "ready" => BluetoothState::Ready,
            "off" => BluetoothState::Off,
            "denied" => BluetoothState::Denied,
            _ => BluetoothState::NoAdapter,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BtDevice {
    pub address: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbDeviceInfo {
    pub name: String,
    pub vid: u16,
    pub pid: u16,
    pub cdc: bool,
    pub product: String,
    pub allowed: bool,
}

pub fn parse_bt_devices(text: &str) -> Vec<BtDevice> {
    let mut out: Vec<BtDevice> = text
        .lines()
        .filter_map(|line| {
            let (address, name) = line.split_once('\t').unwrap_or((line, ""));
            let address = address.trim();
            (!address.is_empty()).then(|| BtDevice {
                address: address.to_string(),
                name: name.trim().to_string(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.address.cmp(&b.address)));
    out.dedup_by(|a, b| a.address == b.address);
    out
}

pub fn parse_usb_devices(text: &str) -> Vec<UsbDeviceInfo> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            let [name, vid, pid, cdc, allowed, product @ ..] = f.as_slice() else {
                return None;
            };
            Some(UsbDeviceInfo {
                name: name.trim().to_string(),
                vid: u16::from_str_radix(vid.trim(), 16).ok()?,
                pid: u16::from_str_radix(pid.trim(), 16).ok()?,
                cdc: cdc.trim() == "1",
                allowed: allowed.trim() == "1",
                product: product.join("\t").trim().to_string(),
            })
        })
        .collect()
}

pub fn is_bt_address(text: &str) -> bool {
    let parts: Vec<&str> = text.trim().split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

pub fn pick_ble(
    wanted: &str,
    seen: &[BtDevice],
    scan: std::time::Duration,
) -> Result<String, String> {
    let w = wanted.trim().to_ascii_lowercase();
    seen.iter()
        .find(|d| {
            d.address.to_ascii_lowercase() == w
                || (!d.name.is_empty() && d.name.to_ascii_lowercase().contains(&w))
        })
        .map(|d| d.address.clone())
        .ok_or_else(|| {
            let names: Vec<String> = seen
                .iter()
                .map(|d| format!("{} {:?}", d.address, d.name))
                .collect();
            format!(
                "no device with that address or name after a {} s scan; seen [{}]",
                scan.as_secs(),
                names.join(", ")
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ble_targets_are_found_by_address_or_part_of_the_name() {
        let seen = parse_bt_devices(
            "AA:BB:CC:DD:EE:01\tvLinker MC-Android\nAA:BB:CC:DD:EE:02\tIOS-Vlink\n",
        );
        let scan = std::time::Duration::from_secs(5);
        assert_eq!(
            pick_ble("mc-android", &seen, scan).unwrap(),
            "AA:BB:CC:DD:EE:01"
        );
        assert_eq!(
            pick_ble("aa:bb:cc:dd:ee:02", &seen, scan).unwrap(),
            "AA:BB:CC:DD:EE:02"
        );
        let e = pick_ble("obdlink", &seen, scan).unwrap_err();
        assert!(e.contains("5 s scan") && e.contains("IOS-Vlink"));
        assert!(is_bt_address("00:1d:a5:68:98:8b"));
        assert!(!is_bt_address("vLinker"));
    }

    #[test]
    fn bluetooth_lists_are_sorted_and_keep_names() {
        let d = parse_bt_devices(
            "AA:BB:CC:DD:EE:01\tOBDII\n\n00:11:22:33:44:55\tAndroid-Vlink\nAA:BB:CC:DD:EE:02\n",
        );
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].name, "");
        assert_eq!(d[1].name, "Android-Vlink");
        assert_eq!(d[2].address, "AA:BB:CC:DD:EE:01");
    }

    #[test]
    fn usb_lists_parse_ids_in_hex() {
        let u = parse_usb_devices(
            "/dev/bus/usb/001/002\t0403\t6001\t0\t1\tFT232R USB UART\nbad line\n/dev/bus/usb/001/003\t1a86\t7523\t0\t0\t\n",
        );
        assert_eq!(u.len(), 2);
        assert_eq!((u[0].vid, u[0].pid), (0x0403, 0x6001));
        assert!(u[0].allowed && !u[0].cdc);
        assert_eq!(u[0].product, "FT232R USB UART");
        assert_eq!(u[1].vid, 0x1A86);
        assert!(!u[1].allowed);
    }

    #[test]
    fn unknown_states_mean_no_adapter() {
        assert_eq!(BluetoothState::from_code("ready"), BluetoothState::Ready);
        assert_eq!(BluetoothState::from_code("denied"), BluetoothState::Denied);
        assert_eq!(BluetoothState::from_code(""), BluetoothState::NoAdapter);
    }
}
