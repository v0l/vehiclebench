use std::fmt::Write;

use crate::model::{
    DID_HARDWARE, DID_SERIAL, DID_SUPPLIER, Module, Scan, Sort, Speaks, State, sorted,
};

pub fn protocol_text(m: &Module) -> String {
    match (m.state, m.speaks, m.obd) {
        (State::NoAnswer, _, _) => "no answer".into(),
        (_, Some(Speaks::Uds), true) => "UDS, OBD".into(),
        (_, Some(Speaks::Kwp), true) => "KWP, OBD".into(),
        (_, Some(s), _) => s.label().into(),
        (_, None, _) => "unknown".into(),
    }
}

fn dash(v: Option<&str>) -> String {
    v.filter(|s| !s.is_empty()).unwrap_or("none").to_string()
}

pub fn row_cells(m: &Module) -> [String; 7] {
    [
        m.request.hex(),
        m.response.hex(),
        m.name.clone(),
        dash(m.part()),
        dash(m.software()),
        m.faults_text(),
        protocol_text(m),
    ]
}

pub const COLUMNS: &[&str] = &[
    "request", "response", "name", "part", "software", "faults", "protocol", "bus",
];

pub fn table(scan: &Scan, sort: Sort) -> String {
    let rows: Vec<Vec<String>> = sorted(&scan.modules, sort)
        .into_iter()
        .map(|m| {
            let mut r = row_cells(m).to_vec();
            r.push(m.bus.clone());
            r
        })
        .collect();
    let mut widths: Vec<usize> = COLUMNS.iter().map(|c| c.len()).collect();
    for r in &rows {
        for (i, c) in r.iter().enumerate() {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    let line = |cells: &[String]| -> String {
        let mut s = String::new();
        for (i, c) in cells.iter().enumerate() {
            if i + 1 == cells.len() {
                s.push_str(c);
            } else {
                let _ = write!(s, "{:<w$}  ", c, w = widths[i]);
            }
        }
        s.trim_end().to_string()
    };
    let mut out = String::new();
    let head: Vec<String> = COLUMNS.iter().map(|c| c.to_string()).collect();
    out.push_str(&line(&head));
    out.push('\n');
    for r in &rows {
        out.push_str(&line(r));
        out.push('\n');
    }
    out
}

pub fn summary(scan: &Scan) -> String {
    let mut s = format!(
        "{} modules answered, {} with faults, {} faults in all",
        scan.answered(),
        scan.modules
            .iter()
            .filter(|m| m.state == State::Faults)
            .count(),
        scan.total_faults()
    );
    if scan.silent() > 0 {
        let _ = write!(s, ", {} expected and silent", scan.silent());
    }
    let _ = write!(
        s,
        " ({} requests in {:.1} s)",
        scan.requests,
        scan.millis as f64 / 1000.0
    );
    if scan.cancelled {
        s.push_str(", cancelled before the end");
    }
    s
}

fn state_mark(m: &Module) -> String {
    match m.state {
        State::Ok => "ok".into(),
        State::Faults if m.fault_count() == 1 => "1 fault".into(),
        State::Faults => format!("{} faults", m.fault_count()),
        State::NoAnswer => "no answer".into(),
    }
}

pub fn text_map(scan: &Scan) -> String {
    let mut out = String::new();
    for (i, b) in scan.buses.iter().enumerate() {
        if i > 0 {
            for g in &scan.gateways {
                if g.to == b.name || g.from == b.name {
                    let other = if g.to == b.name { &g.from } else { &g.to };
                    let _ = writeln!(out, "    |");
                    let _ = writeln!(out, "  [{}] joins {} and {}", g.name, other, b.name);
                    let _ = writeln!(out, "    |");
                }
            }
        }
        let title = if b.note.is_empty() {
            b.name.clone()
        } else {
            format!("{} ({})", b.name, b.note)
        };
        let _ = writeln!(
            out,
            "=== {title} {}",
            "=".repeat(60usize.saturating_sub(title.len() + 5))
        );
        let mods: Vec<&Module> = scan.on_bus(&b.name).collect();
        if mods.is_empty() {
            let _ = writeln!(out, "    (no module found)");
        }
        for m in mods {
            let _ = writeln!(
                out,
                "    +-- [{} {}] {}",
                m.request.hex(),
                m.name,
                state_mark(m)
            );
        }
    }
    let lone: Vec<&crate::model::Gateway> = scan
        .gateways
        .iter()
        .filter(|g| {
            !scan
                .buses
                .iter()
                .skip(1)
                .any(|b| b.name == g.to || b.name == g.from)
        })
        .collect();
    for g in lone {
        let _ = writeln!(out, "  [{}] joins {} and {}", g.name, g.from, g.to);
    }
    out
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn csv(scan: &Scan) -> String {
    let mut out = String::from(
        "request,response,name,name_from,bus,state,protocol,faults,confirmed,part,software,hardware,supplier,serial\n",
    );
    for m in sorted(&scan.modules, Sort::Address) {
        let cells = [
            m.request.hex(),
            m.response.hex(),
            m.name.clone(),
            format!("{:?}", m.name_from).to_lowercase(),
            m.bus.clone(),
            match m.state {
                State::Ok => "ok",
                State::Faults => "faults",
                State::NoAnswer => "no answer",
            }
            .to_string(),
            protocol_text(m),
            m.faults.map(|f| f.count.to_string()).unwrap_or_default(),
            m.faults
                .map(|f| f.confirmed.to_string())
                .unwrap_or_default(),
            m.part().unwrap_or_default().to_string(),
            m.software().unwrap_or_default().to_string(),
            m.id(DID_HARDWARE).unwrap_or_default().to_string(),
            m.id(DID_SUPPLIER).unwrap_or_default().to_string(),
            m.id(DID_SERIAL).unwrap_or_default().to_string(),
        ];
        let line: Vec<String> = cells.iter().map(|c| csv_cell(c)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

pub struct Sheet<'a> {
    pub scan: &'a Scan,
    pub date: String,
    pub adapter: String,
}

pub fn report(sheet: &Sheet) -> String {
    let scan = sheet.scan;
    let mut out = String::new();
    let _ = writeln!(out, "# Vehicle module report");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| | |\n|---|---|\n| VIN | {} |\n| date | {} |\n| adapter | {} |\n| link | {} |\n| scan profile | {} |",
        scan.vin.as_deref().unwrap_or("not read"),
        sheet.date,
        sheet.adapter,
        scan.link,
        scan.profile.as_deref().unwrap_or("none"),
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "{}.", summary(scan));
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| address | name | bus | protocol | faults | part | software |"
    );
    let _ = writeln!(out, "|---|---|---|---|---|---|---|");
    for m in sorted(&scan.modules, Sort::Faults) {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} |",
            m.address(),
            m.name,
            m.bus,
            protocol_text(m),
            m.faults_text(),
            dash(m.part()),
            dash(m.software())
        );
    }
    let notes: Vec<&String> = scan.notes.iter().collect();
    if !notes.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "Notes:");
        for n in notes {
            let _ = writeln!(out, "- {n}");
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "Work done:");
    let _ = writeln!(out);
    let _ = writeln!(out, "Technician:");
    out
}

pub fn json(scan: &Scan) -> String {
    serde_json::to_string_pretty(scan).expect("a scan always serialises")
}

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

pub fn utc_stamp(at: std::time::SystemTime) -> String {
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        t / 3600,
        t % 3600 / 60
    )
}
