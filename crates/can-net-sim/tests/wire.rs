use can_net_sim::wire::{body_bits, crc15, frame_bits, frame_nanos, stuff_count};
use isotp::CanId;

fn bits_of(bytes: &[u8]) -> Vec<bool> {
    bytes
        .iter()
        .flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1 == 1))
        .collect()
}

#[test]
fn crc15_matches_the_published_check_value() {
    assert_eq!(crc15(&bits_of(b"123456789")), 0x059E);
}

#[test]
fn stuffing_counts_a_bit_after_every_five_equal_bits() {
    assert_eq!(stuff_count(&[false; 5]), 1);
    assert_eq!(stuff_count(&[false; 4]), 0);
    assert_eq!(stuff_count(&[false; 9]), 1);
    assert_eq!(stuff_count(&[false; 10]), 2);
    assert_eq!(stuff_count(&[true, false, true, false, true]), 0);
    assert_eq!(
        stuff_count(&[false, false, false, false, false, true, true, true, true]),
        2
    );
}

#[test]
fn an_obd_request_frame_has_its_exact_length_at_500k() {
    let id = CanId::standard(0x7DF);
    let data = [0x02, 0x01, 0x0C, 0x55, 0x55, 0x55, 0x55, 0x55];
    let b = frame_bits(id, &data);
    assert_eq!(b.unstuffed, 98);
    assert_eq!(b.stuff, 4);
    assert_eq!(b.total, 115);
    assert_eq!(frame_nanos(id, &data, 500_000), 230_000);
}

#[test]
fn stuffing_changes_the_duration_of_an_eight_byte_frame() {
    let id = CanId::standard(0x7E8);
    let zeros = frame_bits(id, &[0; 8]);
    let alternating = frame_bits(id, &[0xAA; 8]);
    assert_eq!((zeros.stuff, zeros.total), (15, 126));
    assert_eq!((alternating.stuff, alternating.total), (2, 113));
    assert_eq!(frame_nanos(id, &[0; 8], 500_000), 252_000);
    assert_eq!(frame_nanos(id, &[0xAA; 8], 500_000), 226_000);
    assert_eq!(frame_nanos(id, &[0xAA; 8], 250_000), 452_000);
}

#[test]
fn a_29_bit_frame_carries_the_longer_arbitration_field() {
    let id = CanId::extended(0x18DA_F110);
    let data = [0x10, 0x14, 0x49, 0x02, 0x01, 0x31, 0x44, 0x34];
    let b = frame_bits(id, &data);
    assert_eq!(b.unstuffed, 118);
    assert_eq!(b.stuff, 5);
    assert_eq!(b.total, 136);
    assert_eq!(body_bits(id, &data).len(), 118);
}

#[test]
fn an_empty_frame_with_id_zero_is_the_shortest() {
    let b = frame_bits(CanId::standard(0), &[]);
    assert_eq!((b.unstuffed, b.stuff, b.total), (34, 6, 53));
}
