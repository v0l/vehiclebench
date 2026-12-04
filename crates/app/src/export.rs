use std::time::{SystemTime, UNIX_EPOCH};

use obd::pid_info;

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn parts(at: SystemTime) -> (i64, u32, u32, u32, u32, u32, u32) {
    let d = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64;
    let (year, month, day) = civil(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400) as u32;
    (
        year,
        month,
        day,
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        d.subsec_millis(),
    )
}

pub fn timestamp(at: SystemTime) -> String {
    let (y, mo, d, h, mi, s, ms) = parts(at);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{ms:03}Z")
}

pub fn file_stamp(at: SystemTime) -> String {
    let (y, mo, d, h, mi, s, _) = parts(at);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

fn quoted(cell: &str) -> String {
    if cell.contains([',', '"', '\n']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

fn column_name(pid: u8) -> String {
    match pid_info(pid) {
        Some(i) if i.unit.is_empty() => i.name.to_string(),
        Some(i) => format!("{} ({})", i.name, i.unit),
        None => format!("PID {pid:02X}"),
    }
}

pub fn header(pids: &[u8]) -> String {
    let mut cells = vec!["timestamp".to_string()];
    cells.extend(pids.iter().map(|p| quoted(&column_name(*p))));
    cells.join(",")
}

fn number(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn row(at: SystemTime, pids: &[u8], values: &[(u8, Option<f64>)]) -> String {
    let mut cells = vec![timestamp(at)];
    for pid in pids {
        let v = values.iter().find(|(p, _)| p == pid).and_then(|(_, v)| *v);
        cells.push(v.map(number).unwrap_or_default());
    }
    cells.join(",")
}

#[derive(Clone, Debug)]
pub struct Sample {
    pub at: SystemTime,
    pub values: Vec<(u8, Option<f64>)>,
}

pub fn csv(pids: &[u8], samples: &[Sample]) -> String {
    let mut out = header(pids);
    out.push('\n');
    for s in samples {
        out.push_str(&row(s.at, pids, &s.values));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn timestamps_are_utc_iso() {
        let at = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
        assert_eq!(timestamp(at), "2023-11-14T22:13:20.123Z");
        assert_eq!(file_stamp(at), "20231114-221320");
    }

    #[test]
    fn header_carries_units_and_rows_leave_gaps_for_failures() {
        let at = UNIX_EPOCH + Duration::from_secs(86_400);
        let s = Sample {
            at,
            values: vec![(0x0C, Some(1726.5)), (0x0D, None)],
        };
        let text = csv(&[0x0C, 0x0D], &[s]);
        let mut lines = text.lines();
        assert_eq!(
            lines.next().unwrap(),
            "timestamp,Engine speed (rpm),Vehicle speed (km/h)"
        );
        assert_eq!(lines.next().unwrap(), "1970-01-02T00:00:00.000Z,1726.5,");
    }
}
