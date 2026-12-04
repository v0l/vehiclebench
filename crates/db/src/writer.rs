use crate::error::Error;
use crate::format::*;

pub struct PackWriter {
    entries: Vec<(Vec<u8>, Vec<u8>)>,
    section_target: usize,
    level: i32,
}

impl PackWriter {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            section_target: 64 * 1024,
            level: 3,
        }
    }

    pub fn section_target(mut self, bytes: usize) -> Self {
        self.section_target = bytes.max(1);
        self
    }

    pub fn level(mut self, level: i32) -> Self {
        self.level = level;
        self
    }

    pub fn add(&mut self, key: &str, value: &[u8]) -> Result<(), Error> {
        if key.is_empty() {
            return Err(Error::EmptyKey);
        }
        if key.len() > KEY_WIDTH {
            return Err(Error::KeyTooLong(key.to_string(), KEY_WIDTH));
        }
        if value.len() > u32::MAX as usize {
            return Err(Error::ValueTooLarge(value.len()));
        }
        self.entries.push((key.as_bytes().to_vec(), value.to_vec()));
        Ok(())
    }

    pub fn finish(mut self) -> Result<Vec<u8>, Error> {
        self.entries.sort_by(|a, b| a.0.cmp(&b.0));
        for pair in self.entries.windows(2) {
            if pair[0].0 == pair[1].0 {
                return Err(Error::DuplicateKey(
                    String::from_utf8_lossy(&pair[0].0).into_owned(),
                ));
            }
        }

        let mut sections: Vec<(Vec<u8>, u32)> = Vec::new();
        let mut raw = Vec::new();
        let mut index = Vec::with_capacity(self.entries.len() * INDEX_ENTRY_LEN);
        let mut pending = 0usize;
        for (key, value) in &self.entries {
            if pending > 0 && raw.len() + value.len() > self.section_target {
                sections.push(self.seal(&mut raw)?);
                pending = 0;
            }
            pending += 1;
            let mut padded = [0u8; KEY_WIDTH];
            padded[..key.len()].copy_from_slice(key);
            index.extend_from_slice(&padded);
            index.extend_from_slice(&(sections.len() as u32).to_le_bytes());
            index.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            index.extend_from_slice(&(value.len() as u32).to_le_bytes());
            raw.extend_from_slice(value);
        }
        if pending > 0 {
            sections.push(self.seal(&mut raw)?);
        }

        let table_len = sections.len() * SECTION_ENTRY_LEN;
        let data_start = (HEADER_LEN + table_len + index.len()) as u64;
        let mut table = Vec::with_capacity(table_len);
        let mut at = data_start;
        for (packed, raw_len) in &sections {
            table.extend_from_slice(&at.to_le_bytes());
            table.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            table.extend_from_slice(&raw_len.to_le_bytes());
            table.extend_from_slice(&crc32fast::hash(packed).to_le_bytes());
            at += packed.len() as u64;
        }

        let mut tables_crc = crc32fast::Hasher::new();
        tables_crc.update(&table);
        tables_crc.update(&index);

        let mut out = Vec::with_capacity(at as usize);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        out.extend_from_slice(&(sections.len() as u32).to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&tables_crc.finalize().to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&table);
        out.extend_from_slice(&index);
        for (packed, _) in &sections {
            out.extend_from_slice(packed);
        }
        Ok(out)
    }

    fn seal(&self, raw: &mut Vec<u8>) -> Result<(Vec<u8>, u32), Error> {
        let packed = zstd::bulk::compress(raw, self.level)?;
        let raw_len = raw.len() as u32;
        raw.clear();
        Ok((packed, raw_len))
    }
}

impl Default for PackWriter {
    fn default() -> Self {
        Self::new()
    }
}
