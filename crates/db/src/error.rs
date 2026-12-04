#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a vbdb file: bad magic")]
    BadMagic,
    #[error("unsupported vbdb version {found}, this reader handles {supported}")]
    UnsupportedVersion { found: u32, supported: u32 },
    #[error("vbdb file truncated: {0}")]
    Truncated(&'static str),
    #[error("vbdb file corrupt: {0}")]
    Corrupt(&'static str),
    #[error("vbdb checksum mismatch in {0}")]
    Checksum(&'static str),
    #[error("key {0:?} is longer than the {1} byte key width")]
    KeyTooLong(String, usize),
    #[error("duplicate key {0:?}")]
    DuplicateKey(String),
    #[error("empty key")]
    EmptyKey,
    #[error("value of {0} bytes does not fit a section")]
    ValueTooLarge(usize),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}
