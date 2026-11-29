use crate::Error;
use crate::model::{Checksum, Definition, Endian};
use crate::safety::Rule;

pub const FAMILIES: &[&str] = &["crc32", "sum8", "sum16", "sum32", "none"];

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

fn word(bytes: &[u8], endian: Endian) -> u64 {
    let mut out = 0u64;
    match endian {
        Endian::Big => bytes.iter().for_each(|&b| out = out << 8 | u64::from(b)),
        Endian::Little => bytes
            .iter()
            .rev()
            .for_each(|&b| out = out << 8 | u64::from(b)),
    }
    out
}

fn store(bytes: &mut [u8], endian: Endian, value: u64) {
    let n = bytes.len();
    for i in 0..n {
        let b = (value >> (8 * i)) as u8;
        match endian {
            Endian::Big => bytes[n - 1 - i] = b,
            Endian::Little => bytes[i] = b,
        }
    }
}

fn word_size(family: &str) -> Option<usize> {
    match family {
        "sum8" => Some(1),
        "sum16" => Some(2),
        "sum32" => Some(4),
        _ => None,
    }
}

fn mask(width: u8) -> u64 {
    if width >= 8 {
        u64::MAX
    } else {
        (1u64 << (8 * width)) - 1
    }
}

pub(crate) fn check_block(c: &Checksum, label: &str) -> Result<(), Error> {
    if c.family == "none" {
        return Ok(());
    }
    let bad = |what: String| Err(Error::Invalid(format!("{label}: {what}")));
    if c.start >= c.end {
        return bad(format!(
            "start {:#x} is not below end {:#x}",
            c.start, c.end
        ));
    }
    if !(1..=4).contains(&c.width) {
        return bad(format!("width {} must be 1 to 4 bytes", c.width));
    }
    if c.family == "crc32" && c.width != 4 {
        return bad("crc32 is stored in 4 bytes".into());
    }
    if let Some(size) = word_size(&c.family)
        && !(c.end - c.start).is_multiple_of(size as u64)
    {
        return bad(format!(
            "the range is not a whole number of {size} byte words"
        ));
    }
    let width = u64::from(c.width);
    for at in std::iter::once(c.address).chain(c.complement) {
        if at < c.end && at + width > c.start {
            return bad(format!(
                "the value at {at:#x} lies inside the range it covers"
            ));
        }
    }
    Ok(())
}

fn compute(c: &Checksum, label: &str, image: &[u8]) -> Result<u64, Error> {
    if !FAMILIES.contains(&c.family.as_str()) {
        return Err(Error::refused(
            label,
            Rule::Checksum,
            format!(
                "the checksum family {:?} is not known, so the image cannot be checked and is refused for flashing; known families are {}",
                c.family,
                FAMILIES.join(", ")
            ),
        ));
    }
    check_block(c, label)?;
    let end = c.end as usize;
    let range = image.get(c.start as usize..end).ok_or_else(|| {
        Error::refused(
            label,
            Rule::Checksum,
            format!(
                "the range {:#x} to {:#x} lies outside the image of {} bytes",
                c.start,
                c.end,
                image.len()
            ),
        )
    })?;
    Ok(match c.family.as_str() {
        "crc32" => u64::from(crc32(range)),
        family => {
            let size = word_size(family).expect("sum family");
            range
                .chunks(size)
                .fold(0u64, |acc, w| acc.wrapping_add(word(w, c.endian)))
                & mask(c.width)
        }
    })
}

fn slot<'a>(image: &'a mut [u8], label: &str, at: u64, width: u8) -> Result<&'a mut [u8], Error> {
    let len = image.len();
    image
        .get_mut(at as usize..at as usize + width as usize)
        .ok_or_else(|| {
            Error::refused(
                label,
                Rule::Checksum,
                format!("the stored value at {at:#x} lies outside the image of {len} bytes"),
            )
        })
}

fn read_slot(image: &[u8], label: &str, at: u64, width: u8) -> Result<u64, Error> {
    image
        .get(at as usize..at as usize + width as usize)
        .map(|b| word(b, Endian::Big))
        .ok_or_else(|| {
            Error::refused(
                label,
                Rule::Checksum,
                format!(
                    "the stored value at {at:#x} lies outside the image of {} bytes",
                    image.len()
                ),
            )
        })
}

fn stored(image: &[u8], label: &str, at: u64, c: &Checksum) -> Result<u64, Error> {
    let raw = read_slot(image, label, at, c.width)?;
    let bytes = raw.to_be_bytes();
    Ok(word(&bytes[8 - c.width as usize..], c.endian))
}

fn known(def: &Definition) -> Result<(), Error> {
    if def.checksums.is_empty() {
        return Err(Error::refused(
            if def.title.is_empty() {
                "image"
            } else {
                &def.title
            },
            Rule::Checksum,
            "the definition names no checksum family, so the image cannot be checked and is refused for flashing; add a [[checksums]] block, with family = \"none\" if the ECU has none",
        ));
    }
    Ok(())
}

pub fn fix(def: &Definition, image: &mut [u8]) -> Result<(), Error> {
    known(def)?;
    for (i, c) in def.checksums.iter().enumerate() {
        if c.family == "none" {
            continue;
        }
        let label = c.label(i);
        let value = compute(c, &label, image)?;
        store(slot(image, &label, c.address, c.width)?, c.endian, value);
        if let Some(at) = c.complement {
            store(
                slot(image, &label, at, c.width)?,
                c.endian,
                !value & mask(c.width),
            );
        }
    }
    Ok(())
}

pub fn verify(def: &Definition, image: &[u8]) -> Result<(), Error> {
    known(def)?;
    for (i, c) in def.checksums.iter().enumerate() {
        if c.family == "none" {
            continue;
        }
        let label = c.label(i);
        let value = compute(c, &label, image)?;
        let found = stored(image, &label, c.address, c)?;
        if found != value {
            return Err(Error::refused(
                &label,
                Rule::Checksum,
                format!(
                    "{} over {:#x} to {:#x} is {value:#x}, the image stores {found:#x}",
                    c.family, c.start, c.end
                ),
            ));
        }
        if let Some(at) = c.complement {
            let found = stored(image, &label, at, c)?;
            let want = !value & mask(c.width);
            if found != want {
                return Err(Error::refused(
                    &label,
                    Rule::Checksum,
                    format!("the complement at {at:#x} is {found:#x}, expected {want:#x}"),
                ));
            }
        }
    }
    Ok(())
}
