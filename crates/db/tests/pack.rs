use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use vehiclebench_db::{Error, FORMAT_VERSION, KEY_WIDTH, Pack, PackWriter};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        if new >= layout.size() {
            LIVE.fetch_add(new - layout.size(), Ordering::Relaxed);
        } else {
            LIVE.fetch_sub(layout.size() - new, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

fn code(n: u32) -> String {
    format!("P{:07}", n)
}

fn small_pack(count: u32) -> Vec<u8> {
    let mut w = PackWriter::new().section_target(256);
    for n in 0..count {
        w.add(&code(n * 3), format!("synthetic text {n}").as_bytes())
            .unwrap();
    }
    w.finish().unwrap()
}

#[test]
fn roundtrip_present_and_absent() {
    let pack = Pack::from_bytes(small_pack(500)).unwrap();
    assert_eq!(pack.len(), 500);
    assert!(pack.section_count() > 1);
    for n in 0..500 {
        let got = pack.get_str(&code(n * 3)).unwrap();
        assert_eq!(got.as_deref(), Some(format!("synthetic text {n}").as_str()));
    }
    assert_eq!(pack.get(&code(1)).unwrap(), None);
    assert_eq!(pack.get("").unwrap(), None);
    assert_eq!(pack.get("P-this-key-is-longer-than-width").unwrap(), None);
    assert!(!pack.contains("U9999999"));
}

#[test]
fn insertion_order_does_not_matter_and_keys_are_sorted() {
    let mut w = PackWriter::new();
    for k in ["P0300", "B0001", "U0100", "C0035"] {
        w.add(k, k.as_bytes()).unwrap();
    }
    let pack = Pack::from_bytes(w.finish().unwrap()).unwrap();
    let keys: Vec<&str> = pack.keys().collect();
    assert_eq!(keys, ["B0001", "C0035", "P0300", "U0100"]);
}

#[test]
fn empty_pack_and_empty_value() {
    let pack = Pack::from_bytes(PackWriter::new().finish().unwrap()).unwrap();
    assert!(pack.is_empty());
    assert_eq!(pack.get("P0300").unwrap(), None);

    let mut w = PackWriter::new();
    w.add("P0300", b"").unwrap();
    let pack = Pack::from_bytes(w.finish().unwrap()).unwrap();
    assert_eq!(pack.get("P0300").unwrap(), Some(Vec::new()));
}

#[test]
fn writer_refuses_bad_keys() {
    let mut w = PackWriter::new();
    assert!(matches!(w.add("", b"x"), Err(Error::EmptyKey)));
    let long = "K".repeat(KEY_WIDTH + 1);
    assert!(matches!(w.add(&long, b"x"), Err(Error::KeyTooLong(..))));
    w.add("P0300", b"a").unwrap();
    w.add("P0300", b"b").unwrap();
    assert!(matches!(w.finish(), Err(Error::DuplicateKey(_))));
}

#[test]
fn bad_magic_refused() {
    let mut bytes = small_pack(10);
    bytes[0] = b'X';
    assert!(matches!(Pack::from_bytes(bytes), Err(Error::BadMagic)));
    assert!(matches!(
        Pack::from_bytes(Vec::new()),
        Err(Error::Truncated(_))
    ));
    assert!(matches!(
        Pack::from_bytes(b"hello world, not a pack at all, really".to_vec()),
        Err(Error::BadMagic)
    ));
}

#[test]
fn version_mismatch_refused() {
    for version in [0u32, FORMAT_VERSION + 1, u32::MAX] {
        let mut bytes = small_pack(10);
        bytes[4..8].copy_from_slice(&version.to_le_bytes());
        match Pack::from_bytes(bytes) {
            Err(Error::UnsupportedVersion { found, supported }) => {
                assert_eq!(found, version);
                assert_eq!(supported, FORMAT_VERSION);
            }
            other => panic!("expected version error, got {:?}", other.map(|_| ())),
        }
    }
}

#[test]
fn every_truncation_is_refused() {
    let bytes = small_pack(40);
    for cut in 0..bytes.len() {
        let result = Pack::from_bytes(bytes[..cut].to_vec());
        assert!(result.is_err(), "truncation at {cut} was accepted");
    }
}

#[test]
fn trailing_garbage_refused() {
    let mut bytes = small_pack(40);
    bytes.extend_from_slice(b"extra");
    assert!(matches!(Pack::from_bytes(bytes), Err(Error::Corrupt(_))));
}

#[test]
fn flipped_byte_in_tables_is_refused() {
    let bytes = small_pack(40);
    let tables_end = 32 + 20 * Pack::from_bytes(bytes.clone()).unwrap().section_count() + 40 * 28;
    for at in 32..tables_end {
        let mut copy = bytes.clone();
        copy[at] ^= 0x40;
        assert!(Pack::from_bytes(copy).is_err(), "flip at {at} accepted");
    }
}

#[test]
fn flipped_byte_in_section_fails_only_that_section() {
    let bytes = small_pack(200);
    let clean = Pack::from_bytes(bytes.clone()).unwrap();
    let last = bytes.len() - 3;
    let mut copy = bytes;
    copy[last] ^= 0xff;
    let pack = Pack::from_bytes(copy).unwrap();
    assert_eq!(
        pack.get_str(&code(0)).unwrap(),
        clean.get_str(&code(0)).unwrap()
    );
    assert!(matches!(
        pack.get(&code(199 * 3)),
        Err(Error::Checksum("section data"))
    ));
}

fn patch_with_valid_tables_crc(bytes: &mut [u8], f: impl FnOnce(&mut [u8])) {
    f(bytes);
    let sections = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let entries = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let end = 32 + sections * 20 + entries * (KEY_WIDTH + 12);
    let crc = crc32fast::hash(&bytes[32..end]);
    bytes[24..28].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn index_entry_past_its_section_is_refused() {
    let mut bytes = small_pack(40);
    let sections = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let first_entry = 32 + sections * 20;
    patch_with_valid_tables_crc(&mut bytes, |b| {
        b[first_entry + KEY_WIDTH + 8..first_entry + KEY_WIDTH + 12]
            .copy_from_slice(&u32::MAX.to_le_bytes());
    });
    assert!(matches!(
        Pack::from_bytes(bytes),
        Err(Error::Corrupt("entry outside its section"))
    ));
}

#[test]
fn index_entry_with_missing_section_is_refused() {
    let mut bytes = small_pack(40);
    let sections = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let first_entry = 32 + sections * 20;
    patch_with_valid_tables_crc(&mut bytes, |b| {
        b[first_entry + KEY_WIDTH..first_entry + KEY_WIDTH + 4]
            .copy_from_slice(&9999u32.to_le_bytes());
    });
    assert!(matches!(Pack::from_bytes(bytes), Err(Error::Corrupt(_))));
}

#[test]
fn section_declared_past_end_of_file_is_refused() {
    let mut bytes = small_pack(40);
    patch_with_valid_tables_crc(&mut bytes, |b| {
        b[32 + 8..32 + 12].copy_from_slice(&u32::MAX.to_le_bytes());
    });
    assert!(Pack::from_bytes(bytes).is_err());
}

#[test]
fn huge_declared_counts_do_not_allocate_or_panic() {
    let mut bytes = small_pack(10);
    bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    bytes[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Pack::from_bytes(bytes).is_err());
}

#[test]
fn reader_reads_only_declared_section_bytes() {
    use std::io::{Cursor, Read, Seek, SeekFrom};
    use std::sync::{Arc, Mutex};

    struct Spy {
        inner: Cursor<Vec<u8>>,
        reads: Arc<Mutex<Vec<(u64, usize)>>>,
    }
    impl Read for Spy {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let at = self.inner.position();
            let n = self.inner.read(buf)?;
            self.reads.lock().unwrap().push((at, n));
            Ok(n)
        }
    }
    impl Seek for Spy {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    let bytes = small_pack(300);
    let total = bytes.len() as u64;
    let reads = Arc::new(Mutex::new(Vec::new()));
    let pack = Pack::from_source(Spy {
        inner: Cursor::new(bytes),
        reads: reads.clone(),
    })
    .unwrap();
    let after_open = reads.lock().unwrap().len();
    assert!(pack.section_count() > 2);

    pack.get(&code(150 * 3)).unwrap().unwrap();
    let log = reads.lock().unwrap();
    let section_reads = &log[after_open..];
    let read_total: usize = section_reads.iter().map(|r| r.1).sum();
    assert!(
        (read_total as u64) < total / 2,
        "read {read_total} of {total}"
    );
    for (at, n) in section_reads {
        assert!(*at + *n as u64 <= total);
    }
}

#[test]
fn reads_the_shipped_generic_pack() {
    let bytes = include_bytes!("../../../data/dtc/generic.vldb").to_vec();
    let pack = Pack::from_bytes(bytes).unwrap();
    assert_eq!(pack.len(), 1988);
    assert_eq!(
        pack.get_str("P0133").unwrap().as_deref(),
        Some("oxygen_sensor|slow_response|1|1|||||")
    );
    assert_eq!(pack.get("P2605").unwrap(), None);
}

#[test]
fn one_million_codes_lookup_and_memory() {
    const N: u32 = 1_000_000;
    let mut w = PackWriter::new().section_target(64 * 1024).level(1);
    for n in 0..N {
        w.add(&code(n * 2), format!("text for {n}").as_bytes())
            .unwrap();
    }
    let bytes = w.finish().unwrap();
    let file_len = bytes.len();

    let before = LIVE.load(Ordering::Relaxed);
    let pack = Pack::from_source(std::io::Cursor::new(bytes)).unwrap();
    let after_open = LIVE.load(Ordering::Relaxed);

    let mut hits = 0u32;
    for n in (0..N).step_by(997) {
        let got = pack.get_str(&code(n * 2)).unwrap().unwrap();
        assert_eq!(got, format!("text for {n}"));
        assert_eq!(pack.get(&code(n * 2 + 1)).unwrap(), None);
        hits += 1;
    }
    let after_lookups = LIVE.load(Ordering::Relaxed);

    assert_eq!(pack.len(), N as usize);
    println!("pack file bytes: {file_len}");
    println!("index bytes held by reader: {}", pack.index_bytes());
    println!(
        "heap growth after open: {}",
        after_open.saturating_sub(before)
    );
    println!(
        "heap growth after {hits} lookups: {}",
        after_lookups.saturating_sub(before)
    );
}
