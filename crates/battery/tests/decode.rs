use battery::{Snapshot, by_id};

fn apply(p: &battery::Profile, did: u16, data: &[u8], snap: &mut Snapshot) {
    let d = p.ecus[0].dids.iter().find(|d| d.number() == did).unwrap();
    snap.apply(d, data);
}

#[test]
fn kia_0101_decodes_hand_written_answer() {
    let p = by_id("kia-egmp").unwrap();
    let mut data = vec![0u8; 44];
    data[1] = 0xA0;
    data[7] = 0xFF;
    data[8] = 0x38;
    data[9] = 0x0E;
    data[10] = 0x10;
    data[11] = 0x1C;
    data[12] = 0xFB;
    data[20] = 0xC8;
    data[22] = 0xC3;
    data[26] = 0x7D;
    data[30] = 0x64;
    let mut s = Snapshot::default();
    apply(&p, 0x0101, &data, &mut s);
    assert_eq!(s.signals["soc_bms"], 80.0);
    assert!((s.signals["pack_current"] - -20.0).abs() < 1e-9);
    assert!((s.signals["pack_voltage"] - 360.0).abs() < 1e-9);
    assert_eq!(s.signals["temp_max"], 28.0);
    assert_eq!(s.signals["temp_min"], -5.0);
    assert!((s.signals["cell_max"] - 4.0).abs() < 1e-9);
    assert!((s.signals["cell_min"] - 3.9).abs() < 1e-9);
    assert!((s.signals["aux_voltage"] - 12.5).abs() < 1e-9);
    assert!((s.signals["charged_ah"] - 10.0).abs() < 1e-9);
    assert!((s.signals["discharged_ah"] - 0.0).abs() < 1e-9);
}

#[test]
fn kia_0105_decodes_soh_display_soc_and_limits() {
    let p = by_id("kia-egmp").unwrap();
    let mut data = vec![0u8; 29];
    data[13] = 0x27;
    data[14] = 0x10;
    data[22] = 0x03;
    data[23] = 0x7A;
    data[28] = 0xB4;
    let mut s = Snapshot::default();
    apply(&p, 0x0105, &data, &mut s);
    assert_eq!(s.signals["charge_power_limit"], 100.0);
    assert!((s.signals["soh"] - 89.0).abs() < 1e-9);
    assert_eq!(s.signals["soc_display"], 90.0);
}

#[test]
fn kia_cell_pages_fill_by_page_position() {
    let p = by_id("kia-egmp").unwrap();
    let mut s = Snapshot::default();
    let mut page = vec![0u8; 33];
    page[1..].fill(0xC8);
    apply(&p, 0x0102, &page, &mut s);
    page[1..].fill(0xC3);
    page[2] = 0xBE;
    apply(&p, 0x0103, &page, &mut s);
    assert_eq!(s.cells.len(), 64);
    assert!((s.cells[0].unwrap() - 4.0).abs() < 1e-9);
    assert!((s.cells[33].unwrap() - 3.8).abs() < 1e-9);
    let sum = s.summary();
    assert_eq!(sum.cell_count, 64);
    assert!((sum.cell_spread.unwrap() - 0.2).abs() < 1e-9);
}

#[test]
fn vw_answers_decode_with_e_up_scales() {
    let p = by_id("vw-meb").unwrap();
    let mut s = Snapshot::default();
    apply(&p, 0x1E3B, &[0x05, 0xA0], &mut s);
    assert!((s.signals["pack_voltage"] - 360.0).abs() < 1e-9);
    apply(&p, 0x1E3D, &[0x07, 0xBC], &mut s);
    assert!((s.signals["pack_current"] - 16.0).abs() < 1e-9);
    apply(&p, 0x028C, &[0xC8], &mut s);
    assert!((s.signals["soc_bms"] - 80.0).abs() < 1e-9);
    apply(&p, 0x1E33, &[0x40, 0x00], &mut s);
    assert!((s.signals["cell_max"] - 4.0).abs() < 1e-9);
    apply(&p, 0x2A0B, &[0x05, 0x80], &mut s);
    assert!((s.signals["temp_1"] - 22.0).abs() < 1e-9);
    apply(&p, 0x02BD, &[0x00, 0x01, 0xE2, 0x40], &mut s);
    assert_eq!(s.signals["odometer"], 123456.0);
}

#[test]
fn short_answer_is_reported_not_guessed() {
    let p = by_id("kia-egmp").unwrap();
    let mut s = Snapshot::default();
    apply(&p, 0x0101, &[0u8; 10], &mut s);
    assert!(!s.failures.is_empty());
    assert!(!s.signals.contains_key("pack_voltage"));
}
