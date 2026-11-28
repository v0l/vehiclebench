#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Hex,
    Text,
}

fn normal(command: &str) -> String {
    command
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

fn kind_of(command: &str) -> Option<Kind> {
    match normal(command).as_str() {
        "0902" | "22F190" | "22F18C" => Some(Kind::Hex),
        "STSN" => Some(Kind::Text),
        _ => None,
    }
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn scrub_text(line: &str) -> String {
    line.chars()
        .map(|c| if c.is_ascii_alphanumeric() { 'X' } else { c })
        .collect()
}

fn header_and_tail(s: &str) -> (usize, usize) {
    let upper = s.to_ascii_uppercase();
    if upper.as_bytes().get(1) == Some(&b':') {
        return (2, 0);
    }
    if upper.starts_with("486B") || upper.starts_with("686B") {
        return (6, 2);
    }
    if upper.starts_with("18DA") || upper.starts_with("18DB") {
        return (8, 0);
    }
    if s.len() % 2 == 1 {
        return (3, 0);
    }
    (0, 0)
}

fn scrub_compact(s: &str) -> String {
    let (head, tail) = header_and_tail(s);
    if s.len() < head + tail {
        return s.to_string();
    }
    let end = s.len() - tail;
    let pairs: Vec<&str> = (head..end.saturating_sub(1))
        .step_by(2)
        .map(|i| &s[i..i + 2])
        .collect();
    let mut out = String::from(&s[..head]);
    for (i, pair) in pairs.iter().enumerate() {
        let next = pairs.get(i + 1).copied();
        let byte = u8::from_str_radix(pair, 16).unwrap_or(0);
        let protocol = (byte == 0x49 && next == Some("02"))
            || (byte == 0x62 && next.is_some_and(|n| n.eq_ignore_ascii_case("F1")));
        if byte.is_ascii_alphanumeric() && !protocol {
            out.push_str("58");
        } else {
            out.push_str(pair);
        }
    }
    out.push_str(&s[head + pairs.len() * 2..]);
    out
}

fn scrub_hex(line: &str) -> String {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    if !is_hex(&compact.replacen(':', "", 1)) {
        return line.to_string();
    }
    let scrubbed = scrub_compact(&compact);
    let mut it = scrubbed.chars();
    line.chars()
        .map(|c| {
            if c.is_whitespace() {
                c
            } else {
                it.next().unwrap_or(c)
            }
        })
        .collect()
}

pub fn scrub_lines(lines: &[String]) -> Vec<String> {
    let mut kind: Option<Kind> = None;
    lines
        .iter()
        .map(|line| {
            if let Some(command) = line.strip_prefix('>') {
                kind = kind_of(command);
                return line.clone();
            }
            let (Some(k), Some(answer)) = (kind, line.strip_prefix('<')) else {
                return line.clone();
            };
            let body = answer.trim();
            let scrubbed = match k {
                Kind::Text => scrub_text(body),
                Kind::Hex => scrub_hex(body),
            };
            format!("< {scrubbed}")
        })
        .collect()
}

pub fn log_text(lines: &[String], scrub: bool) -> String {
    let mut text = String::from("# recorded by diagbench app\n");
    let lines = if scrub {
        text.push_str("# VIN and serial numbers scrubbed\n");
        scrub_lines(lines)
    } else {
        lines.to_vec()
    };
    for l in &lines {
        text.push_str(l);
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn can_vin_frames_are_scrubbed_and_keep_their_shape() {
        let got = scrub_lines(&lines(&[
            "> 0902",
            "< 7E81014490201314434",
            "< 7E82147503030523535",
            "< 7E82242313233343536",
            "> 010C",
            "< 7E804410C1AF8",
        ]));
        assert_eq!(got[1], "< 7E81014490201585858");
        assert_eq!(got[2], "< 7E82158585858585858");
        assert_eq!(got[3], "< 7E82258585858585858");
        assert_eq!(got[5], "< 7E804410C1AF8");
    }

    #[test]
    fn numbered_and_legacy_lines_keep_their_shape() {
        let got = scrub_lines(&lines(&[
            "> 0902",
            "< 49 02 01 00 00 00 31",
            "< 49 02 02 44 34 47 50",
            "< 014",
            "< 0: 49 02 01 31 44 34",
            "< 1: 47 50 30 30 52 35 35",
        ]));
        assert_eq!(got[1], "< 49 02 01 00 00 00 58");
        assert_eq!(got[2], "< 49 02 02 58 58 58 58");
        assert_eq!(got[3], "< 014");
        assert_eq!(got[4], "< 0: 49 02 01 58 58 58");
        assert_eq!(got[5], "< 1: 58 58 58 58 58 58 58");
    }

    #[test]
    fn uds_serial_and_adapter_serial_are_scrubbed() {
        let got = scrub_lines(&lines(&[
            "> 22F18C",
            "< 7E8100E62F18C414243",
            "> STSN",
            "< ab12 cd",
        ]));
        assert_eq!(got[1], "< 7E8100E62F18C585858");
        assert_eq!(got[3], "< XXXX XX");
    }

    #[test]
    fn other_traffic_and_errors_are_untouched() {
        let input = lines(&["> 0902", "< NO DATA", "> 03", "< 7E8024300"]);
        assert_eq!(scrub_lines(&input), input);
    }

    #[test]
    fn log_text_notes_the_scrub() {
        let t = log_text(&lines(&["> ATZ"]), true);
        assert!(t.contains("scrubbed"));
        assert!(!log_text(&lines(&["> ATZ"]), false).contains("scrubbed"));
    }
}
