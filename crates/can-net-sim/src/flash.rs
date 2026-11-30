use crate::config::{FlashConfig, FlashFaults, SecurityConfig};
use crate::ecu::{
    Answer, NEGATIVE, NRC_BAD_LENGTH, NRC_CONDITIONS_NOT_CORRECT, NRC_INVALID_KEY,
    NRC_NOT_IN_SESSION, NRC_OUT_OF_RANGE, NRC_SECURITY_DENIED, NRC_SEQUENCE_ERROR,
    NRC_SUB_FUNCTION_NOT_SUPPORTED, simulator_key,
};

pub const NRC_UPLOAD_DOWNLOAD_NOT_ACCEPTED: u8 = 0x70;
pub const NRC_PROGRAMMING_FAILURE: u8 = 0x72;
pub const NRC_WRONG_BLOCK_SEQUENCE: u8 = 0x73;
pub const ROUTINE_ERASE: u16 = 0xFF00;
pub const ROUTINE_CHECK: u16 = 0x0202;
pub const CHECKSUM_BYTES: usize = 4;

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

pub fn stock_image(cfg: &FlashConfig) -> Vec<u8> {
    let size = cfg.size as usize;
    let mut state = cfg.fill_seed;
    let mut image: Vec<u8> = (0..size)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect();
    image[..cfg.ident.len()].copy_from_slice(cfg.ident.as_bytes());
    seal(&mut image);
    image
}

pub fn seal(image: &mut [u8]) {
    let end = image.len() - CHECKSUM_BYTES;
    let crc = crc32(&image[..end]);
    image[end..].copy_from_slice(&crc.to_be_bytes());
}

pub fn sealed(image: &[u8]) -> bool {
    let end = image.len() - CHECKSUM_BYTES;
    image[end..] == crc32(&image[..end]).to_be_bytes()
}

#[derive(Clone, Debug)]
struct Transfer {
    upload: bool,
    offset: usize,
    size: usize,
    done: usize,
    next: u8,
    last: Option<(usize, usize)>,
}

#[derive(Clone, Debug)]
pub struct Flash {
    pub cfg: FlashConfig,
    pub memory: Vec<u8>,
    erased: Vec<bool>,
    pub valid: bool,
    pub unlocked: bool,
    seed: Option<u32>,
    seeds: u32,
    transfer: Option<Transfer>,
    blocks: u32,
    pub power_lost: bool,
    pub erases: u32,
    pub checks: u32,
    pub written_blocks: u32,
}

fn negative(service: u8, code: u8) -> Option<Answer> {
    Some(Answer {
        pending: 0,
        reply: vec![NEGATIVE, service, code],
    })
}

fn positive(reply: Vec<u8>) -> Option<Answer> {
    Some(Answer { pending: 0, reply })
}

fn number(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0u64, |acc, b| acc << 8 | u64::from(*b))
}

fn split_alfid(rest: &[u8]) -> Option<(u64, u64)> {
    let (&alfid, rest) = rest.split_first()?;
    let (size_len, addr_len) = (usize::from(alfid >> 4), usize::from(alfid & 0x0F));
    if !(1..=4).contains(&size_len) || !(1..=4).contains(&addr_len) {
        return None;
    }
    if rest.len() != size_len + addr_len {
        return None;
    }
    Some((number(&rest[..addr_len]), number(&rest[addr_len..])))
}

impl Flash {
    pub fn new(cfg: &FlashConfig) -> Self {
        let memory = stock_image(cfg);
        Flash {
            erased: vec![false; memory.len()],
            memory,
            cfg: cfg.clone(),
            valid: true,
            unlocked: false,
            seed: None,
            seeds: 0,
            transfer: None,
            blocks: 0,
            power_lost: false,
            erases: 0,
            checks: 0,
            written_blocks: 0,
        }
    }

    pub fn faults_mut(&mut self) -> &mut FlashFaults {
        &mut self.cfg.faults
    }

    pub fn reset(&mut self) {
        self.unlocked = false;
        self.seed = None;
        self.transfer = None;
    }

    pub fn security_levels(&self) -> [u8; 2] {
        let l = self.cfg.security.level;
        [l, l + 1]
    }

    fn range(&self, address: u64, size: u64) -> Option<usize> {
        let start = u64::from(self.cfg.start);
        let end = start + u64::from(self.cfg.size);
        (size > 0 && address >= start && address + size <= end).then(|| (address - start) as usize)
    }

    fn gate(&self, service: u8, session: u8) -> Option<Option<Answer>> {
        if session != self.cfg.session {
            return Some(negative(service, NRC_NOT_IN_SESSION));
        }
        if !self.unlocked {
            return Some(negative(service, NRC_SECURITY_DENIED));
        }
        None
    }

    pub fn security(&mut self, rest: &[u8], session: u8) -> Option<Answer> {
        let (&level, key) = rest.split_first()?;
        let s: SecurityConfig = self.cfg.security.clone();
        if session != s.session {
            return negative(0x27, NRC_NOT_IN_SESSION);
        }
        if level == s.level {
            if self.unlocked {
                return positive(vec![0x67, level, 0, 0, 0, 0]);
            }
            self.seeds += 1;
            let seed = s.seed.wrapping_add(self.seeds.wrapping_mul(0x0101_0101));
            self.seed = Some(seed);
            let mut out = vec![0x67, level];
            out.extend(seed.to_be_bytes());
            return positive(out);
        }
        let Some(seed) = self.seed.take() else {
            return negative(0x27, NRC_SEQUENCE_ERROR);
        };
        if key == simulator_key(&s, seed).to_be_bytes() {
            self.unlocked = true;
            return positive(vec![0x67, level]);
        }
        negative(0x27, NRC_INVALID_KEY)
    }

    pub fn read_memory(&mut self, rest: &[u8], session: u8) -> Option<Answer> {
        if let Some(a) = self.gate(0x23, session) {
            return a;
        }
        let Some((address, size)) = split_alfid(rest) else {
            return negative(0x23, NRC_BAD_LENGTH);
        };
        if size > u64::from(self.cfg.block) - 1 {
            return negative(0x23, NRC_OUT_OF_RANGE);
        }
        let Some(offset) = self.range(address, size) else {
            return negative(0x23, NRC_OUT_OF_RANGE);
        };
        let mut out = vec![0x63];
        out.extend_from_slice(&self.memory[offset..offset + size as usize]);
        positive(out)
    }

    pub fn request_transfer(&mut self, service: u8, rest: &[u8], session: u8) -> Option<Answer> {
        if let Some(a) = self.gate(service, session) {
            return a;
        }
        let Some((&format, rest)) = rest.split_first() else {
            return negative(service, NRC_BAD_LENGTH);
        };
        if format != 0 {
            return negative(service, NRC_OUT_OF_RANGE);
        }
        let Some((address, size)) = split_alfid(rest) else {
            return negative(service, NRC_BAD_LENGTH);
        };
        let Some(offset) = self.range(address, size) else {
            return negative(service, NRC_OUT_OF_RANGE);
        };
        if self.transfer.is_some() {
            return negative(service, NRC_CONDITIONS_NOT_CORRECT);
        }
        let upload = service == 0x35;
        if !upload
            && !self.erased[offset..offset + size as usize]
                .iter()
                .all(|e| *e)
        {
            return negative(service, NRC_UPLOAD_DOWNLOAD_NOT_ACCEPTED);
        }
        self.transfer = Some(Transfer {
            upload,
            offset,
            size: size as usize,
            done: 0,
            next: 1,
            last: None,
        });
        self.blocks = 0;
        let b = self.cfg.block.to_be_bytes();
        positive(vec![service + 0x40, 0x20, b[0], b[1]])
    }

    pub fn transfer_data(&mut self, rest: &[u8]) -> Option<Answer> {
        let Some((&seq, data)) = rest.split_first() else {
            return negative(0x36, NRC_BAD_LENGTH);
        };
        let max = usize::from(self.cfg.block) - 2;
        let Some(t) = self.transfer.clone() else {
            return negative(0x36, NRC_SEQUENCE_ERROR);
        };
        if t.upload {
            return self.upload_block(t, seq, max);
        }
        self.blocks += 1;
        let faults = &mut self.cfg.faults;
        if faults.drop_block == Some(self.blocks) {
            faults.drop_block = None;
            self.blocks -= 1;
            return None;
        }
        let repeat = t.done > 0 && seq == t.next.wrapping_sub(1);
        if repeat {
            return positive(vec![0x76, seq]);
        }
        if seq != t.next {
            return negative(0x36, NRC_WRONG_BLOCK_SEQUENCE);
        }
        if data.is_empty() || data.len() > max {
            return negative(0x36, NRC_BAD_LENGTH);
        }
        if t.done + data.len() > t.size {
            return negative(0x36, NRC_OUT_OF_RANGE);
        }
        let at = t.offset + t.done;
        if !self.erased[at..at + data.len()].iter().all(|e| *e) {
            return negative(0x36, NRC_PROGRAMMING_FAILURE);
        }
        let power_loss = self.cfg.faults.power_loss_block == Some(self.blocks);
        let take = if power_loss {
            data.len() / 2
        } else {
            data.len()
        };
        for (i, &b) in data[..take].iter().enumerate() {
            let cell = at + i;
            if self.cfg.faults.stuck_byte == Some(cell as u32) {
                continue;
            }
            self.memory[cell] = b;
            self.erased[cell] = false;
        }
        if power_loss {
            self.cfg.faults.power_loss_block = None;
            self.power_lost = true;
            self.valid = false;
            self.reset();
            return None;
        }
        self.written_blocks += 1;
        if let Some(t) = self.transfer.as_mut() {
            t.done += data.len();
            t.next = t.next.wrapping_add(1);
        }
        positive(vec![0x76, seq])
    }

    fn upload_block(&mut self, t: Transfer, seq: u8, max: usize) -> Option<Answer> {
        let (start, len) = if seq == t.next && t.done < t.size {
            (t.done, max.min(t.size - t.done))
        } else if let Some(last) = t.last.filter(|_| seq == t.next.wrapping_sub(1)) {
            last
        } else if seq == t.next {
            return negative(0x36, NRC_SEQUENCE_ERROR);
        } else {
            return negative(0x36, NRC_WRONG_BLOCK_SEQUENCE);
        };
        if let Some(tr) = self.transfer.as_mut()
            && seq == tr.next
        {
            tr.done += len;
            tr.next = tr.next.wrapping_add(1);
            tr.last = Some((start, len));
        }
        let mut out = vec![0x76, seq];
        let at = t.offset + start;
        out.extend_from_slice(&self.memory[at..at + len]);
        positive(out)
    }

    pub fn exit(&mut self, rest: &[u8]) -> Option<Answer> {
        if !rest.is_empty() {
            return negative(0x37, NRC_BAD_LENGTH);
        }
        match &self.transfer {
            Some(t) if t.done == t.size => {
                self.transfer = None;
                positive(vec![0x77])
            }
            _ => negative(0x37, NRC_SEQUENCE_ERROR),
        }
    }

    pub fn routine(&mut self, rest: &[u8], session: u8) -> Option<Answer> {
        if rest.len() < 3 {
            return negative(0x31, NRC_BAD_LENGTH);
        }
        let (sub, id, data) = (rest[0], u16::from_be_bytes([rest[1], rest[2]]), &rest[3..]);
        if id != ROUTINE_ERASE && id != ROUTINE_CHECK {
            return negative(0x31, NRC_OUT_OF_RANGE);
        }
        if sub != 0x01 {
            return negative(0x31, NRC_SUB_FUNCTION_NOT_SUPPORTED);
        }
        if let Some(a) = self.gate(0x31, session) {
            return a;
        }
        if self.cfg.faults.refuse_routine == Some(id) {
            return negative(0x31, NRC_CONDITIONS_NOT_CORRECT);
        }
        let echo = [0x71, 0x01, rest[1], rest[2]];
        if id == ROUTINE_ERASE {
            let Some((address, size)) = split_alfid(data) else {
                return negative(0x31, NRC_BAD_LENGTH);
            };
            let Some(offset) = self.range(address, size) else {
                return negative(0x31, NRC_OUT_OF_RANGE);
            };
            let end = offset + size as usize;
            self.memory[offset..end].fill(0xFF);
            self.erased[offset..end].fill(true);
            self.valid = false;
            self.transfer = None;
            self.erases += 1;
            let mut reply = echo.to_vec();
            reply.push(0x00);
            return Some(Answer {
                pending: self.cfg.erase_pending,
                reply,
            });
        }
        if !data.is_empty() {
            return negative(0x31, NRC_BAD_LENGTH);
        }
        self.checks += 1;
        self.valid = sealed(&self.memory) || self.cfg.faults.blind_check;
        let mut reply = echo.to_vec();
        reply.push(if self.valid { 0x00 } else { 0x01 });
        Some(Answer {
            pending: self.cfg.check_pending,
            reply,
        })
    }
}
