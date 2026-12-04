use link::{BtDevice, Link};

use crate::target::{BtCarrier, Protocol};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guess {
    Xtool,
    Stn,
    Elm,
    Unknown,
}

impl Guess {
    pub fn label(self) -> &'static str {
        match self {
            Guess::Xtool => "XTOOL A30M",
            Guess::Stn => "OBDLink or STN",
            Guess::Elm => "ELM327 or clone",
            Guess::Unknown => "unknown adapter, checked on connect",
        }
    }
}

const ELM_NAMES: &[&str] = &[
    "obdii", "obd2", "elm", "vlink", "v-link", "vgate", "icar", "veepeak", "konnwei", "carista",
    "kw902", "kw903", "viecar", "obd",
];

pub fn guess_by_name(name: &str) -> Guess {
    let lower = name.to_ascii_lowercase();
    if xtool::is_xtool_name(name) {
        Guess::Xtool
    } else if lower.contains("obdlink") || lower.contains("stn") {
        Guess::Stn
    } else if ELM_NAMES.iter().any(|n| lower.contains(n)) {
        Guess::Elm
    } else {
        Guess::Unknown
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
    Elm,
    Xtool,
    Probe,
}

pub fn resolve(protocol: Protocol, name: &str) -> Resolved {
    match protocol {
        Protocol::Elm => Resolved::Elm,
        Protocol::Xtool => Resolved::Xtool,
        Protocol::Auto => match guess_by_name(name) {
            Guess::Xtool => Resolved::Xtool,
            Guess::Stn | Guess::Elm => Resolved::Elm,
            Guess::Unknown => Resolved::Probe,
        },
    }
}

pub fn shown_protocol(protocol: Protocol, name: &str) -> String {
    match protocol {
        Protocol::Elm => "ELM327 or STN, set by you".into(),
        Protocol::Xtool => "XTOOL A30M, set by you".into(),
        Protocol::Auto => guess_by_name(name).label().into(),
    }
}

pub fn answers_elm(link: &mut dyn Link) -> bool {
    let before = link.timeout();
    link.set_timeout(std::time::Duration::from_millis(1500));
    let _ = link.discard_input();
    let answered = link.send(b"ATI\r").is_ok()
        && link
            .read_until(b'>')
            .map(|bytes| {
                let text = String::from_utf8_lossy(&bytes).to_ascii_uppercase();
                text.contains("ELM") || text.contains("STN") || text.contains("OBD")
            })
            .unwrap_or(false);
    link.set_timeout(before);
    let _ = link.discard_input();
    answered
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BtEntry {
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub advertising: bool,
    pub advert_address: String,
}

impl BtEntry {
    pub fn badge(&self) -> &'static str {
        match (self.paired, self.advertising) {
            (true, true) => "paired, LE",
            (true, false) => "paired",
            (false, true) => "LE",
            (false, false) => "saved",
        }
    }

    pub fn label(&self) -> String {
        if self.name.is_empty() {
            self.address.clone()
        } else {
            format!("{} {}", self.name, self.address)
        }
    }
}

fn same_address(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

fn same_name(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

pub fn merge(paired: &[BtDevice], seen: &[BtDevice]) -> Vec<BtEntry> {
    let mut out: Vec<BtEntry> = paired
        .iter()
        .map(|d| BtEntry {
            address: d.address.clone(),
            name: d.name.clone(),
            paired: true,
            advertising: false,
            advert_address: String::new(),
        })
        .collect();
    for d in seen {
        let slot = out
            .iter_mut()
            .position(|e| {
                same_address(&e.address, &d.address) || same_address(&e.advert_address, &d.address)
            })
            .or_else(|| {
                out.iter()
                    .position(|e| e.paired && !e.advertising && same_name(&e.name, &d.name))
            });
        match slot {
            Some(i) => {
                let e = &mut out[i];
                e.advertising = true;
                e.advert_address = d.address.clone();
                if e.name.is_empty() {
                    e.name = d.name.clone();
                }
            }
            None => out.push(BtEntry {
                address: d.address.clone(),
                name: d.name.clone(),
                paired: false,
                advertising: true,
                advert_address: d.address.clone(),
            }),
        }
    }
    out.sort_by(|a, b| {
        let rank = |e: &BtEntry| match guess_by_name(&e.name) {
            Guess::Unknown => 1,
            _ => 0,
        };
        rank(a)
            .cmp(&rank(b))
            .then(
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase()),
            )
            .then(a.address.cmp(&b.address))
    });
    out
}

pub fn choose_carrier(forced: BtCarrier, paired: bool, opens_classic: bool) -> BtCarrier {
    match forced {
        BtCarrier::Classic | BtCarrier::Ble => forced,
        BtCarrier::Auto if paired && opens_classic => BtCarrier::Classic,
        BtCarrier::Auto => BtCarrier::Ble,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(address: &str, name: &str) -> BtDevice {
        BtDevice {
            address: address.into(),
            name: name.into(),
        }
    }

    #[test]
    fn a_paired_device_and_its_advert_merge_by_address_or_name() {
        let paired = [
            dev("AA:00:00:00:00:01", "OBDII"),
            dev("AA:00:00:00:00:02", "vLinker MC"),
        ];
        let seen = [
            dev("aa:00:00:00:00:01", "OBDII"),
            dev("BB:00:00:00:00:09", "vLinker MC"),
            dev("CC:00:00:00:00:03", "Beacon"),
        ];
        let rows = merge(&paired, &seen);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows.iter().filter(|r| r.paired && r.advertising).count(), 2);
        assert_eq!(
            rows.iter().find(|r| r.name == "Beacon").unwrap().badge(),
            "LE"
        );
    }

    #[test]
    fn an_a30m_name_selects_xtool_and_an_unknown_name_probes() {
        assert_eq!(resolve(Protocol::Auto, "A30M-0042"), Resolved::Xtool);
        assert_eq!(resolve(Protocol::Auto, "OBDLink MX+"), Resolved::Elm);
        assert_eq!(resolve(Protocol::Auto, "OBDII"), Resolved::Elm);
        assert_eq!(resolve(Protocol::Auto, "Allstric"), Resolved::Probe);
        assert_eq!(resolve(Protocol::Elm, "A30M-0042"), Resolved::Elm);
        assert_eq!(shown_protocol(Protocol::Auto, "A30M-0042"), "XTOOL A30M");
        assert_eq!(
            shown_protocol(Protocol::Auto, "OBDLink MX+"),
            "OBDLink or STN"
        );
    }

    #[test]
    fn the_carrier_is_classic_only_for_a_paired_device_that_offers_it() {
        assert_eq!(
            choose_carrier(BtCarrier::Auto, true, true),
            BtCarrier::Classic
        );
        assert_eq!(choose_carrier(BtCarrier::Auto, false, true), BtCarrier::Ble);
        assert_eq!(choose_carrier(BtCarrier::Auto, true, false), BtCarrier::Ble);
        assert_eq!(choose_carrier(BtCarrier::Ble, true, true), BtCarrier::Ble);
    }

    #[test]
    fn an_unknown_name_that_answers_ati_is_probed_as_elm_and_a_clone_is_flagged_later() {
        let (link, _sim) = elm_sim::spawn(elm_sim::Profile::clone_v21(), elm_sim::Car::default());
        let mut link: Box<dyn Link> = Box::new(link);
        assert!(answers_elm(link.as_mut()));
        let target = crate::target::Target::default();
        let opened = crate::target::open_by_protocol(&target, link, "Allstric").unwrap();
        assert!(matches!(opened.carrier, crate::target::Carrier::Elm(_)));
    }
}
