use std::env;
use std::fs;
use std::sync::Mutex;
use std::sync::OnceLock;

use vehiclebench_db::{
    Pack, PackWriter, generic_pack_text, load_packs, make_pack_len, make_pack_names,
    make_pack_text, set_active_make, set_generic_pack, set_make_pack,
};

fn lock() -> &'static Mutex<()> {
    static CELL: OnceLock<Mutex<()>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(()))
}

fn write_pack(dir: &std::path::Path, name: &str, rows: &[(&str, &str)]) {
    let mut w = PackWriter::new();
    for (k, v) in rows {
        w.add(k, v.as_bytes()).unwrap();
    }
    fs::write(dir.join(format!("{name}.vbdb")), w.finish().unwrap()).unwrap();
}

#[test]
fn make_pack_lookup_returns_the_row_and_clears_with_a_new_pack() {
    let _guard = lock().lock().unwrap();
    let mut w = PackWriter::new();
    w.add("P0420", b"catalyst below its threshold").unwrap();
    w.add("B1342", b"ECU internal failure").unwrap();
    set_make_pack(Pack::from_bytes(w.finish().unwrap()).unwrap());

    assert_eq!(
        make_pack_text("P0420").as_deref(),
        Some("catalyst below its threshold")
    );
    assert_eq!(make_pack_text("P0300"), None);
    assert_eq!(make_pack_len(), 2);

    let mut w = PackWriter::new();
    w.add("P0300", b"misfire in cylinder set").unwrap();
    set_make_pack(Pack::from_bytes(w.finish().unwrap()).unwrap());
    assert_eq!(make_pack_text("P0420"), None);
    assert_eq!(
        make_pack_text("P0300").as_deref(),
        Some("misfire in cylinder set")
    );

    let mut g = PackWriter::new();
    g.add("U3000", b"Control module").unwrap();
    set_generic_pack(Pack::from_bytes(g.finish().unwrap()).unwrap());
    assert_eq!(
        generic_pack_text("U3000").as_deref(),
        Some("Control module")
    );
    assert_eq!(generic_pack_text("P0300"), None);
    assert_eq!(make_pack_text("U3000"), None);
}

#[test]
fn the_data_dir_picks_a_make_by_name_and_activation_loads_it() {
    let _guard = lock().lock().unwrap();
    let dir = env::temp_dir().join(format!("vb-reg-{}", std::process::id()));
    let db = dir.join("db");
    fs::create_dir_all(&db).unwrap();
    write_pack(&db, "DG_HYUNDAI_V15_40", &[("B1000", "SRSCM fault")]);
    write_pack(&db, "DG_BENZ_V24_92", &[("B1000", "airbag unit")]);
    write_pack(&db, "generic", &[("U3000", "Control module")]);
    unsafe { env::set_var("VEHICLEBENCH_DIR", &dir) };

    load_packs();

    let names = make_pack_names();
    assert_eq!(names, vec!["BENZ", "HYUNDAI"]);
    set_active_make("");
    assert_eq!(
        make_pack_len(),
        0,
        "nothing is active until a make is picked"
    );
    assert_eq!(make_pack_text("B1000"), None);

    assert!(set_active_make("HYUNDAI"));
    assert_eq!(make_pack_text("B1000").as_deref(), Some("SRSCM fault"));
    assert!(
        set_active_make("benz"),
        "the name matches case insensitively"
    );
    assert_eq!(make_pack_text("B1000").as_deref(), Some("airbag unit"));
    assert!(!set_active_make("TESLA"));

    assert_eq!(
        generic_pack_text("U3000").as_deref(),
        Some("Control module")
    );

    unsafe { env::remove_var("VEHICLEBENCH_DIR") };
    fs::remove_dir_all(&dir).unwrap();
}
