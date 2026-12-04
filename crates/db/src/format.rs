pub const MAGIC: [u8; 4] = *b"VBDB";
pub const FORMAT_VERSION: u32 = 1;
pub const KEY_WIDTH: usize = 16;

pub(crate) const HEADER_LEN: usize = 32;
pub(crate) const SECTION_ENTRY_LEN: usize = 20;
pub(crate) const INDEX_ENTRY_LEN: usize = KEY_WIDTH + 12;

pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

pub(crate) fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
