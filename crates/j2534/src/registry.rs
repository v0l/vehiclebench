use std::path::{Path, PathBuf};

use crate::discover::DeviceEntry;

pub const REGISTRY_PATH: &str = r"SOFTWARE\PassThruSupport.04.04";

pub const REGISTRY_PROTOCOLS: &[&str] = &[
    "CAN",
    "ISO15765",
    "ISO14230",
    "ISO9141",
    "J1850PWM",
    "J1850VPW",
    "SCI_A_ENGINE",
    "SCI_A_TRANS",
    "SCI_B_ENGINE",
    "SCI_B_TRANS",
];

pub const PROCESS_BITS: u32 = usize::BITS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryFields {
    pub key: String,
    pub name: Option<String>,
    pub vendor: Option<String>,
    pub library: Option<String>,
    pub protocols: Vec<String>,
    pub view: &'static str,
}

pub fn pe_bits(path: &Path) -> Option<u32> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut dos = [0u8; 64];
    f.read_exact(&mut dos).ok()?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    let pe_at = u32::from_le_bytes(dos[60..64].try_into().ok()?) as u64;
    f.seek(SeekFrom::Start(pe_at)).ok()?;
    let mut head = [0u8; 6];
    f.read_exact(&mut head).ok()?;
    if &head[..4] != b"PE\0\0" {
        return None;
    }
    match u16::from_le_bytes([head[4], head[5]]) {
        0x014C | 0x01C4 => Some(32),
        0x8664 | 0xAA64 => Some(64),
        _ => None,
    }
}

pub fn wrong_bits_reason(library_bits: u32, process_bits: u32) -> String {
    let fix = if library_bits == 32 && process_bits == 64 {
        "Run the 32 bit build of vehiclebench (target i686-pc-windows-msvc), or install the 32 bit helper process (j2534-helper.exe, beside vehiclebench.exe)"
    } else {
        "Run the 64 bit build of vehiclebench"
    };
    format!(
        "this is a {library_bits} bit library and vehiclebench is a {process_bits} bit program, so Windows cannot load it into this process. {fix}"
    )
}

pub fn bits_problem(path: &Path, process_bits: u32) -> Option<String> {
    pe_bits(path)
        .filter(|b| *b != process_bits)
        .map(|b| wrong_bits_reason(b, process_bits))
}

pub fn expand_env(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let var = &after[..end];
                match std::env::var(var) {
                    Ok(v) if !var.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(var);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn entry_from_registry(f: RegistryFields, process_bits: u32) -> DeviceEntry {
    let source = format!("registry HKLM\\{REGISTRY_PATH}\\{} ({})", f.key, f.view);
    let name = f
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| f.key.clone());
    let vendor = f.vendor.unwrap_or_default();
    let Some(raw) = f.library.filter(|l| !l.trim().is_empty()) else {
        return DeviceEntry {
            name,
            vendor,
            library: PathBuf::new(),
            protocols: f.protocols,
            source,
            problem: Some("the registry entry has no FunctionLibrary".into()),
        };
    };
    let library = PathBuf::from(expand_env(raw.trim()));
    let problem = if !library.exists() {
        Some(format!("{} does not exist", library.display()))
    } else if crate::remote::needs_helper(pe_bits(&library), process_bits)
        && crate::remote::helper_path().is_some()
    {
        None
    } else {
        bits_problem(&library, process_bits)
    };
    DeviceEntry {
        name,
        vendor,
        library,
        protocols: f.protocols,
        source,
        problem,
    }
}

pub fn merge_views(entries: Vec<DeviceEntry>) -> Vec<DeviceEntry> {
    let mut out: Vec<DeviceEntry> = Vec::new();
    for e in entries {
        let same = out.iter().any(|o| {
            o.name == e.name
                && o.library
                    .as_os_str()
                    .eq_ignore_ascii_case(e.library.as_os_str())
        });
        if !same {
            out.push(e);
        }
    }
    out
}

#[cfg(windows)]
pub fn read_registry() -> Vec<DeviceEntry> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut found = Vec::new();
    for (view, flag) in [
        ("64 bit view", KEY_WOW64_64KEY),
        ("32 bit view", KEY_WOW64_32KEY),
    ] {
        let Ok(root) = hklm.open_subkey_with_flags(REGISTRY_PATH, KEY_READ | flag) else {
            continue;
        };
        for key in root.enum_keys().flatten() {
            let Ok(sub) = root.open_subkey_with_flags(&key, KEY_READ | flag) else {
                continue;
            };
            let text = |n: &str| sub.get_value::<String, _>(n).ok();
            let protocols = REGISTRY_PROTOCOLS
                .iter()
                .filter(|p| sub.get_value::<u32, _>(**p).is_ok_and(|v| v != 0))
                .map(|p| p.to_string())
                .collect();
            found.push(entry_from_registry(
                RegistryFields {
                    name: text("Name"),
                    vendor: text("Vendor"),
                    library: text("FunctionLibrary"),
                    protocols,
                    view,
                    key,
                },
                PROCESS_BITS,
            ));
        }
    }
    merge_views(found)
}

#[cfg(not(windows))]
pub fn read_registry() -> Vec<DeviceEntry> {
    Vec::new()
}
