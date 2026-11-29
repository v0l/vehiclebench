use std::path::PathBuf;

use j2534::registry::{
    RegistryFields, bits_problem, entry_from_registry, expand_env, merge_views, pe_bits,
    wrong_bits_reason,
};
use j2534::{DeviceEntry, J2534Error, resolve_in};

fn pe_file(name: &str, machine: u16) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vehiclebench-pe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut bytes = vec![0u8; 0x80];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60..64].copy_from_slice(&0x40u32.to_le_bytes());
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn fields(library: &str) -> RegistryFields {
    RegistryFields {
        key: "Tactrix".into(),
        name: Some("OpenPort 2.0".into()),
        vendor: Some("Tactrix Inc.".into()),
        library: Some(library.into()),
        protocols: vec!["CAN".into(), "ISO15765".into()],
        view: "32 bit view",
    }
}

#[test]
fn the_machine_field_tells_32_from_64_bit() {
    assert_eq!(pe_bits(&pe_file("a32.dll", 0x014C)), Some(32));
    assert_eq!(pe_bits(&pe_file("a64.dll", 0x8664)), Some(64));
    assert_eq!(pe_bits(&pe_file("arm64.dll", 0xAA64)), Some(64));
    assert_eq!(pe_bits(&pe_file("odd.dll", 0x1234)), None);
}

#[test]
fn a_non_pe_file_has_no_bitness() {
    let dir = std::env::temp_dir().join(format!("vehiclebench-pe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("text.dll");
    std::fs::write(&path, b"not a library").unwrap();
    assert_eq!(pe_bits(&path), None);
    assert_eq!(bits_problem(&path, 64), None);
    assert_eq!(pe_bits(&dir.join("missing.dll")), None);
}

#[test]
fn a_32_bit_library_in_a_64_bit_process_is_refused_with_the_way_out() {
    let path = pe_file("op20pt32.dll", 0x014C);
    let p = bits_problem(&path, 64).expect("mismatch");
    assert!(p.contains("32 bit library"), "{p}");
    assert!(p.contains("64 bit program"), "{p}");
    assert!(p.contains("i686-pc-windows-msvc"), "{p}");
    assert!(p.contains("32 bit helper process"), "{p}");
    assert_eq!(bits_problem(&path, 32), None);
    assert!(wrong_bits_reason(64, 32).contains("Run the 64 bit build"));
}

#[test]
fn loading_a_32_bit_library_in_a_64_bit_process_is_an_error_not_a_crash() {
    if usize::BITS != 64 {
        return;
    }
    let path = pe_file("op20pt32-load.dll", 0x014C);
    let e = j2534::Library::load(&path, "OpenPort").expect_err("refused");
    assert!(matches!(e, J2534Error::Load { .. }), "{e}");
    assert!(e.to_string().contains("32 bit library"), "{e}");
}

#[test]
fn registry_fields_become_a_device_entry() {
    let path = pe_file("op20pt32-entry.dll", 0x8664);
    let e = entry_from_registry(fields(path.to_str().unwrap()), 64);
    assert_eq!(e.name, "OpenPort 2.0");
    assert_eq!(e.vendor, "Tactrix Inc.");
    assert_eq!(e.library, path);
    assert_eq!(e.protocols, vec!["CAN", "ISO15765"]);
    assert_eq!(
        e.source,
        "registry HKLM\\SOFTWARE\\PassThruSupport.04.04\\Tactrix (32 bit view)"
    );
    assert_eq!(e.problem, None);
}

#[test]
fn registry_entries_say_what_is_wrong_with_them() {
    let missing = entry_from_registry(fields("C:\\nowhere\\op20pt32.dll"), 64);
    assert!(missing.problem.unwrap().contains("does not exist"));
    let wide = pe_file("op20pt32-wide.dll", 0x014C);
    let e = entry_from_registry(fields(wide.to_str().unwrap()), 64);
    assert!(e.problem.unwrap().contains("32 bit library"));
    let mut none = fields("x");
    none.library = None;
    none.name = None;
    let e = entry_from_registry(none, 64);
    assert_eq!(e.name, "Tactrix");
    assert!(e.problem.unwrap().contains("no FunctionLibrary"));
}

#[test]
fn a_listed_32_bit_device_resolves_to_a_load_error_naming_the_fix() {
    let wide = pe_file("op20pt32-resolve.dll", 0x014C);
    let known = vec![entry_from_registry(fields(wide.to_str().unwrap()), 64)];
    let e = resolve_in("openport", &known).expect_err("refused");
    assert!(matches!(e, J2534Error::Load { .. }), "{e}");
    assert!(e.to_string().contains("32 bit helper process"), "{e}");
}

#[test]
fn both_registry_views_list_a_device_once() {
    let a = entry_from_registry(fields("C:\\A\\op.dll"), 64);
    let mut b = a.clone();
    b.library = PathBuf::from("c:\\a\\OP.DLL");
    let other = DeviceEntry {
        name: "Other".into(),
        ..a.clone()
    };
    let merged = merge_views(vec![a, b, other]);
    assert_eq!(merged.len(), 2);
}

#[test]
fn environment_variables_in_library_paths_are_expanded() {
    unsafe { std::env::set_var("VEHICLEBENCH_TEST_ROOT", "C:\\Tools") };
    assert_eq!(
        expand_env("%VEHICLEBENCH_TEST_ROOT%\\op.dll"),
        "C:\\Tools\\op.dll"
    );
    assert_eq!(
        expand_env("%NO_SUCH_VEHICLEBENCH_VAR%\\x"),
        "%NO_SUCH_VEHICLEBENCH_VAR%\\x"
    );
    assert_eq!(expand_env("100%"), "100%");
}
