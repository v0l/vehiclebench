use obd::{Dtc, dtc_meaning};
use vehiclebench_db::{Pack, PackWriter, set_generic_pack, set_make_pack};

fn code(s: &str) -> Dtc {
    Dtc::parse(s).unwrap()
}

#[test]
fn the_make_pack_text_wins_and_the_generic_pack_fills_the_gaps() {
    let mut w = PackWriter::new();
    w.add("U0100", b"Lost communication with ECM").unwrap();
    w.add("P0133", b"oxygen sensor slow").unwrap();
    set_make_pack(Pack::from_bytes(w.finish().unwrap()).unwrap());

    assert_eq!(
        dtc_meaning(code("U0100")).text(),
        "Lost communication with ECM"
    );
    assert_eq!(dtc_meaning(code("P0133")).text(), "oxygen sensor slow");
    assert_eq!(
        dtc_meaning(code("P0420")).text(),
        "Bank 1 catalytic converter system: cleaning less than it should"
    );
    assert_eq!(dtc_meaning(code("U3000")).text(), "network, reserved range");

    let mut g = PackWriter::new();
    g.add("U3000", b"Control module").unwrap();
    set_generic_pack(Pack::from_bytes(g.finish().unwrap()).unwrap());
    assert_eq!(dtc_meaning(code("U3000")).text(), "Control module");
    assert_eq!(
        dtc_meaning(code("P0AFA")).text(),
        "powertrain, standard code: hybrid propulsion"
    );
}
