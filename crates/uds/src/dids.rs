pub const DID_ACTIVE_SESSION: u16 = 0xF186;
pub const DID_SPARE_PART_NUMBER: u16 = 0xF187;
pub const DID_ECU_SERIAL_NUMBER: u16 = 0xF18C;
pub const DID_VIN: u16 = 0xF190;
pub const DID_SUPPLIER_SOFTWARE_VERSION: u16 = 0xF195;

pub const STANDARD_DIDS: &[(u16, &str)] = &[
    (0xF180, "bootSoftwareIdentification"),
    (0xF181, "applicationSoftwareIdentification"),
    (0xF182, "applicationDataIdentification"),
    (0xF186, "activeDiagnosticSession"),
    (0xF187, "vehicleManufacturerSparePartNumber"),
    (0xF188, "vehicleManufacturerECUSoftwareNumber"),
    (0xF189, "vehicleManufacturerECUSoftwareVersionNumber"),
    (0xF18A, "systemSupplierIdentifier"),
    (0xF18B, "ECUManufacturingDate"),
    (0xF18C, "ECUSerialNumber"),
    (0xF18D, "supportedFunctionalUnits"),
    (0xF190, "VIN"),
    (0xF191, "vehicleManufacturerECUHardwareNumber"),
    (0xF192, "systemSupplierECUHardwareNumber"),
    (0xF193, "systemSupplierECUHardwareVersionNumber"),
    (0xF194, "systemSupplierECUSoftwareNumber"),
    (0xF195, "systemSupplierECUSoftwareVersionNumber"),
    (0xF197, "systemNameOrEngineType"),
    (0xF199, "programmingDate"),
    (0xF19D, "ECUInstallationDate"),
];

pub fn did_name(did: u16) -> Option<&'static str> {
    STANDARD_DIDS
        .iter()
        .find(|(d, _)| *d == did)
        .map(|(_, n)| *n)
}

pub fn did_range(did: u16) -> &'static str {
    match did {
        0x0000..=0x00FF => "reserved by ISO and SAE",
        0x0100..=0xEFFF | 0xF010..=0xF0FF => "vehicle manufacturer specific",
        0xF000..=0xF00F => "network configuration for tractor trailer applications",
        0xF100..=0xF17F | 0xF1A0..=0xF1EF => "identification option, vehicle manufacturer specific",
        0xF180..=0xF19F => "standardised identification",
        0xF1F0..=0xF1FF => "identification option, system supplier specific",
        0xF200..=0xF2FF => "periodic data identifier",
        0xF300..=0xF3FF => "dynamically defined data identifier",
        0xF400..=0xF5FF => "OBD data identifier",
        0xF600..=0xF7FF => "OBD monitor data identifier",
        0xF800..=0xF8FF => "OBD info type identifier",
        0xF900..=0xF9FF => "tachograph",
        0xFA00..=0xFA0F => "airbag deployment",
        0xFA10..=0xFAFF => "safety system",
        0xFB00..=0xFCFF => "reserved for legislative use",
        0xFD00..=0xFEFF => "system supplier specific",
        0xFF00..=0xFFFF => "reserved by ISO and SAE",
    }
}

pub fn parse_did(text: &str) -> Option<u16> {
    let t = text.trim();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    if t.is_empty() || t.len() > 4 {
        return None;
    }
    u16::from_str_radix(t, 16).ok()
}

pub fn session_name(kind: u8) -> &'static str {
    match kind {
        0x01 => "default",
        0x02 => "programming",
        0x03 => "extended",
        0x04 => "safety system",
        0x40..=0x5F => "vehicle manufacturer specific",
        0x60..=0x7E => "system supplier specific",
        _ => "reserved",
    }
}

pub fn format_value(did: u16, value: &[u8]) -> String {
    let printable = !value.is_empty()
        && value
            .iter()
            .all(|b| b.is_ascii_graphic() || *b == b' ' || *b == 0);
    if did == DID_ACTIVE_SESSION && value.len() == 1 {
        return format!("{:02X} ({})", value[0], session_name(value[0]));
    }
    let hex: Vec<String> = value.iter().map(|b| format!("{b:02X}")).collect();
    if printable {
        let text: String = value
            .iter()
            .filter(|b| **b != 0)
            .map(|&b| b as char)
            .collect();
        return format!("{:?} ({})", text.trim_end(), hex.join(" "));
    }
    hex.join(" ")
}
