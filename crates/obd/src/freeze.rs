use crate::dtc::Dtc;
use crate::pids::{DecodeError, Reading, check_negative, pid_info};

pub const SERVICE_FREEZE_FRAME: u8 = 0x02;
pub const PID_FREEZE_DTC: u8 = 0x02;

fn freeze_data(pid: u8, frame: u8, payload: &[u8]) -> Result<&[u8], DecodeError> {
    check_negative(SERVICE_FREEZE_FRAME, payload)?;
    if payload.len() < 3 || payload[0] != 0x42 || payload[1] != pid || payload[2] != frame {
        return Err(DecodeError::WrongReply {
            service: SERVICE_FREEZE_FRAME,
            pid,
            got: payload.to_vec(),
        });
    }
    Ok(&payload[3..])
}

pub fn freeze_supported(frame: u8, base: u8, payload: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let data = freeze_data(base, frame, payload)?;
    Ok(crate::pids::supported_from_bitmap(base, data))
}

pub fn decode_freeze_pid(pid: u8, frame: u8, payload: &[u8]) -> Result<Reading, DecodeError> {
    let info = pid_info(pid).ok_or(DecodeError::UnknownPid(pid))?;
    let data = freeze_data(pid, frame, payload)?;
    if data.len() < info.bytes {
        return Err(DecodeError::Short {
            pid,
            need: info.bytes,
            got: data.len(),
        });
    }
    Ok(Reading {
        pid,
        name: info.name,
        value: info.value(&data[..info.bytes]),
        unit: info.unit,
    })
}

pub fn decode_freeze_dtc(frame: u8, payload: &[u8]) -> Result<Option<Dtc>, DecodeError> {
    let data = freeze_data(PID_FREEZE_DTC, frame, payload)?;
    if data.len() < 2 {
        return Err(DecodeError::Short {
            pid: PID_FREEZE_DTC,
            need: 2,
            got: data.len(),
        });
    }
    let dtc = Dtc::from_bytes(data[0], data[1]);
    Ok((dtc.0 != 0).then_some(dtc))
}

pub fn encode_pid_value(pid: u8, value: f64) -> Option<Vec<u8>> {
    let info = pid_info(pid)?;
    let zero = vec![0u8; info.bytes];
    let mut one = zero.clone();
    *one.last_mut()? = 1;
    let base = info.value(&zero);
    let step = info.value(&one) - base;
    if step == 0.0 {
        return None;
    }
    let max = ((1u64 << (info.bytes * 8)) - 1) as f64;
    let raw = ((value - base) / step).round().clamp(0.0, max) as u64;
    Some(raw.to_be_bytes()[8 - info.bytes..].to_vec())
}
