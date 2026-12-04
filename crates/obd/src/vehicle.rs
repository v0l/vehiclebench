use crate::pids::{DecodeError, check_negative};

pub const PID_VIN: u8 = 0x02;
pub const PID_CALIBRATION_ID: u8 = 0x04;
pub const PID_CVN: u8 = 0x06;

const CALIBRATION_ID_LEN: usize = 16;
const CVN_LEN: usize = 4;

fn info_body(pid: u8, payloads: &[Vec<u8>], with_count: bool) -> Result<Vec<u8>, DecodeError> {
    let mut parts: Vec<(u8, &[u8])> = Vec::new();
    for payload in payloads {
        check_negative(0x09, payload)?;
        if payload.len() < 2 || payload[0] != 0x49 || payload[1] != pid {
            return Err(DecodeError::WrongReply {
                service: 0x09,
                pid,
                got: payload.clone(),
            });
        }
        match (with_count, payload.get(2)) {
            (_, None) => {}
            (true, Some(_)) => parts.push((0, &payload[3..])),
            (false, Some(&n)) => parts.push((n, &payload[3..])),
        }
    }
    parts.sort_by_key(|(n, _)| *n);
    Ok(parts.iter().flat_map(|(_, d)| d.iter().copied()).collect())
}

pub fn decode_calibration_ids(
    payloads: &[Vec<u8>],
    with_count: bool,
) -> Result<Vec<String>, DecodeError> {
    let body = info_body(PID_CALIBRATION_ID, payloads, with_count)?;
    Ok(body
        .chunks(CALIBRATION_ID_LEN)
        .map(|chunk| {
            chunk
                .iter()
                .take_while(|b| **b != 0)
                .filter(|b| b.is_ascii_graphic() || **b == b' ')
                .map(|&b| b as char)
                .collect::<String>()
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .collect())
}

pub fn decode_cvns(payloads: &[Vec<u8>], with_count: bool) -> Result<Vec<String>, DecodeError> {
    let body = info_body(PID_CVN, payloads, with_count)?;
    Ok(body
        .as_chunks::<CVN_LEN>()
        .0
        .iter()
        .map(|c| c.iter().map(|b| format!("{b:02X}")).collect())
        .collect())
}

pub fn encode_calibration_ids(ids: &[&str], with_count: bool) -> Vec<Vec<u8>> {
    let mut body = Vec::new();
    for id in ids {
        let mut b = id.as_bytes().to_vec();
        b.resize(CALIBRATION_ID_LEN, 0);
        body.extend(b);
    }
    encode_info(PID_CALIBRATION_ID, ids.len(), &body, with_count)
}

pub fn encode_cvns(cvns: &[[u8; 4]], with_count: bool) -> Vec<Vec<u8>> {
    let body: Vec<u8> = cvns.iter().flatten().copied().collect();
    encode_info(PID_CVN, cvns.len(), &body, with_count)
}

fn encode_info(pid: u8, count: usize, body: &[u8], with_count: bool) -> Vec<Vec<u8>> {
    if with_count {
        let mut out = vec![0x49, pid, count as u8];
        out.extend_from_slice(body);
        return vec![out];
    }
    body.chunks(4)
        .enumerate()
        .map(|(i, chunk)| {
            let mut out = vec![0x49, pid, i as u8 + 1];
            out.extend_from_slice(chunk);
            out.resize(7, 0);
            out
        })
        .collect()
}
