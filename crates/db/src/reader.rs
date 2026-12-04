use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::error::Error;
use crate::format::*;

trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

#[derive(Clone, Copy)]
struct Section {
    offset: u64,
    packed_len: u32,
    raw_len: u32,
    crc: u32,
}

struct Inner {
    source: Box<dyn Source>,
    cached: Option<(u32, Arc<Vec<u8>>)>,
}

pub struct Pack {
    sections: Vec<Section>,
    index: Vec<u8>,
    entries: usize,
    inner: Mutex<Inner>,
}

impl Pack {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::from_source(File::open(path)?)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, Error> {
        Self::from_source(std::io::Cursor::new(bytes))
    }

    pub fn from_source<S: Read + Seek + Send + 'static>(mut source: S) -> Result<Self, Error> {
        let actual_len = source.seek(SeekFrom::End(0))?;
        source.seek(SeekFrom::Start(0))?;
        if actual_len < MAGIC.len() as u64 {
            return Err(Error::Truncated("header"));
        }
        let mut head = [0u8; HEADER_LEN];
        let want = (HEADER_LEN as u64).min(actual_len) as usize;
        source.read_exact(&mut head[..want])?;
        if head[..4] != MAGIC {
            return Err(Error::BadMagic);
        }
        if want < HEADER_LEN {
            return Err(Error::Truncated("header"));
        }
        let version = u32_at(&head, 4);
        if version != FORMAT_VERSION {
            return Err(Error::UnsupportedVersion {
                found: version,
                supported: FORMAT_VERSION,
            });
        }
        let entries = u32_at(&head, 8) as usize;
        let section_count = u32_at(&head, 12) as usize;
        let declared_len = u64_at(&head, 16);
        let tables_crc = u32_at(&head, 24);
        if declared_len != actual_len {
            return Err(if actual_len < declared_len {
                Error::Truncated("file shorter than declared length")
            } else {
                Error::Corrupt("file longer than declared length")
            });
        }

        let table_len = section_count
            .checked_mul(SECTION_ENTRY_LEN)
            .ok_or(Error::Corrupt("section count"))?;
        let index_len = entries
            .checked_mul(INDEX_ENTRY_LEN)
            .ok_or(Error::Corrupt("entry count"))?;
        let data_start = (HEADER_LEN as u64)
            .checked_add(table_len as u64)
            .and_then(|v| v.checked_add(index_len as u64))
            .ok_or(Error::Corrupt("table sizes"))?;
        if data_start > actual_len {
            return Err(Error::Truncated("section table or index"));
        }

        let mut table = vec![0u8; table_len];
        source.read_exact(&mut table)?;
        let mut index = vec![0u8; index_len];
        source.read_exact(&mut index)?;
        let mut crc = crc32fast::Hasher::new();
        crc.update(&table);
        crc.update(&index);
        if crc.finalize() != tables_crc {
            return Err(Error::Checksum("section table and index"));
        }

        let mut sections = Vec::with_capacity(section_count);
        let mut expected_offset = data_start;
        for chunk in table.as_chunks::<SECTION_ENTRY_LEN>().0.iter() {
            let section = Section {
                offset: u64_at(chunk, 0),
                packed_len: u32_at(chunk, 8),
                raw_len: u32_at(chunk, 12),
                crc: u32_at(chunk, 16),
            };
            if section.offset != expected_offset {
                return Err(Error::Corrupt("section offset"));
            }
            expected_offset = section
                .offset
                .checked_add(section.packed_len as u64)
                .ok_or(Error::Corrupt("section length"))?;
            if expected_offset > actual_len {
                return Err(Error::Truncated("section data"));
            }
            sections.push(section);
        }
        if expected_offset != actual_len {
            return Err(Error::Corrupt("trailing bytes after last section"));
        }

        let mut previous: Option<&[u8]> = None;
        for entry in index.as_chunks::<INDEX_ENTRY_LEN>().0.iter() {
            let key = trim_key(&entry[..KEY_WIDTH]);
            if key.is_empty() {
                return Err(Error::Corrupt("empty key in index"));
            }
            if let Some(prev) = previous
                && prev >= key
            {
                return Err(Error::Corrupt("index not sorted"));
            }
            previous = Some(key);
            let section = u32_at(entry, KEY_WIDTH) as usize;
            let offset = u32_at(entry, KEY_WIDTH + 4) as u64;
            let len = u32_at(entry, KEY_WIDTH + 8) as u64;
            let Some(section) = sections.get(section) else {
                return Err(Error::Corrupt("index points at missing section"));
            };
            if offset + len > section.raw_len as u64 {
                return Err(Error::Corrupt("entry outside its section"));
            }
        }

        Ok(Self {
            sections,
            index,
            entries,
            inner: Mutex::new(Inner {
                source: Box::new(source),
                cached: None,
            }),
        })
    }

    pub fn len(&self) -> usize {
        self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries == 0
    }

    pub fn section_count(&self) -> usize {
        self.sections.len()
    }

    pub fn index_bytes(&self) -> usize {
        self.index.len() + self.sections.len() * std::mem::size_of::<Section>()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.find(key).is_some()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.index
            .as_chunks::<INDEX_ENTRY_LEN>()
            .0
            .iter()
            .map(|e| std::str::from_utf8(trim_key(&e[..KEY_WIDTH])).unwrap_or(""))
    }

    pub fn get(&self, key: &str) -> Result<Option<Vec<u8>>, Error> {
        let Some(at) = self.find(key) else {
            return Ok(None);
        };
        let entry = &self.index[at * INDEX_ENTRY_LEN..(at + 1) * INDEX_ENTRY_LEN];
        let section = u32_at(entry, KEY_WIDTH);
        let offset = u32_at(entry, KEY_WIDTH + 4) as usize;
        let len = u32_at(entry, KEY_WIDTH + 8) as usize;
        let raw = self.section(section)?;
        Ok(Some(raw[offset..offset + len].to_vec()))
    }

    pub fn get_str(&self, key: &str) -> Result<Option<String>, Error> {
        match self.get(key)? {
            None => Ok(None),
            Some(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| Error::Corrupt("value is not utf-8")),
        }
    }

    fn find(&self, key: &str) -> Option<usize> {
        let key = key.as_bytes();
        if key.is_empty() || key.len() > KEY_WIDTH {
            return None;
        }
        let (mut lo, mut hi) = (0usize, self.entries);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let at = mid * INDEX_ENTRY_LEN;
            let probe = trim_key(&self.index[at..at + KEY_WIDTH]);
            match probe.cmp(key) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(mid),
            }
        }
        None
    }

    fn section(&self, id: u32) -> Result<Arc<Vec<u8>>, Error> {
        let mut inner = self.inner.lock().unwrap();
        if let Some((cached_id, data)) = &inner.cached
            && *cached_id == id
        {
            return Ok(data.clone());
        }
        let section = self.sections[id as usize];
        inner.source.seek(SeekFrom::Start(section.offset))?;
        let mut packed = vec![0u8; section.packed_len as usize];
        inner.source.read_exact(&mut packed)?;
        if crc32fast::hash(&packed) != section.crc {
            return Err(Error::Checksum("section data"));
        }
        let raw = zstd::bulk::decompress(&packed, section.raw_len as usize)
            .map_err(|_| Error::Corrupt("section does not decompress"))?;
        if raw.len() != section.raw_len as usize {
            return Err(Error::Corrupt("section length differs from declared"));
        }
        let raw = Arc::new(raw);
        inner.cached = Some((id, raw.clone()));
        Ok(raw)
    }
}

fn trim_key(padded: &[u8]) -> &[u8] {
    let end = padded.iter().position(|&b| b == 0).unwrap_or(padded.len());
    &padded[..end]
}
