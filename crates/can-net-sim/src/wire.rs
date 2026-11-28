use isotp::CanId;

pub type Nanos = u64;

pub const MS: Nanos = 1_000_000;
pub const US: Nanos = 1_000;

pub const TAIL_BITS: u32 = 10;
pub const INTERFRAME_BITS: u32 = 3;
pub const ERROR_FRAME_BITS: u32 = 6 + 6 + 8;
pub const SUSPEND_BITS: u32 = 8;
pub const RECOVERY_SEQUENCES: u32 = 128;
pub const RECOVERY_SEQUENCE_BITS: u32 = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameBits {
    pub unstuffed: u32,
    pub stuff: u32,
    pub total: u32,
}

impl FrameBits {
    pub fn stuffed_body(&self) -> u32 {
        self.unstuffed + self.stuff
    }

    pub fn corrupted_total(&self) -> u32 {
        self.stuffed_body() + 3 + ERROR_FRAME_BITS + INTERFRAME_BITS
    }
}

fn push(bits: &mut Vec<bool>, value: u32, width: u32) {
    for i in (0..width).rev() {
        bits.push((value >> i) & 1 == 1);
    }
}

pub fn crc15(bits: &[bool]) -> u16 {
    let mut crc: u16 = 0;
    for &b in bits {
        let next = b ^ ((crc >> 14) & 1 == 1);
        crc = (crc << 1) & 0x7FFF;
        if next {
            crc ^= 0x4599;
        }
    }
    crc
}

pub fn body_bits(id: CanId, data: &[u8]) -> Vec<bool> {
    let mut bits = vec![false];
    let dlc = data.len().min(8) as u32;
    if id.is_extended() {
        let raw = id.raw();
        push(&mut bits, raw >> 18, 11);
        bits.push(true);
        bits.push(true);
        push(&mut bits, raw & 0x3FFFF, 18);
        bits.push(false);
        bits.push(false);
        bits.push(false);
    } else {
        push(&mut bits, id.raw(), 11);
        bits.push(false);
        bits.push(false);
        bits.push(false);
    }
    push(&mut bits, dlc, 4);
    for b in data.iter().take(8) {
        push(&mut bits, u32::from(*b), 8);
    }
    let crc = crc15(&bits);
    push(&mut bits, u32::from(crc), 15);
    bits
}

pub fn stuff_count(bits: &[bool]) -> u32 {
    let mut count = 0;
    let mut last = None;
    let mut run = 0;
    for &b in bits {
        if Some(b) == last {
            run += 1;
        } else {
            last = Some(b);
            run = 1;
        }
        if run == 5 {
            count += 1;
            last = Some(!b);
            run = 1;
        }
    }
    count
}

pub fn frame_bits(id: CanId, data: &[u8]) -> FrameBits {
    let body = body_bits(id, data);
    let stuff = stuff_count(&body);
    let unstuffed = body.len() as u32;
    FrameBits {
        unstuffed,
        stuff,
        total: unstuffed + stuff + TAIL_BITS + INTERFRAME_BITS,
    }
}

pub fn bits_to_nanos(bits: u64, bitrate: u32) -> Nanos {
    ((u128::from(bits) * 1_000_000_000) / u128::from(bitrate.max(1))) as Nanos
}

pub fn frame_nanos(id: CanId, data: &[u8], bitrate: u32) -> Nanos {
    bits_to_nanos(u64::from(frame_bits(id, data).total), bitrate)
}

pub fn arbitration_key(id: CanId) -> (u32, bool, u32) {
    if id.is_extended() {
        (id.raw() >> 18, true, id.raw() & 0x3FFFF)
    } else {
        (id.raw(), false, 0)
    }
}
