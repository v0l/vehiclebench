use uuid::Uuid;

pub const fn uuid16(short: u16) -> Uuid {
    Uuid::from_u128(((short as u128) << 96) | 0x0000_0000_0000_1000_8000_0080_5F9B_34FB)
}

const fn is_base16(uuid: Uuid) -> Option<u16> {
    let v = uuid.as_u128();
    if v & 0xFFFF_0000_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF == 0x0000_0000_0000_1000_8000_0080_5F9B_34FB {
        Some((v >> 96) as u16)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownLayout {
    pub name: &'static str,
    pub service: Uuid,
    pub notify: Uuid,
    pub write: Uuid,
}

pub const KNOWN_LAYOUTS: &[KnownLayout] = &[
    KnownLayout {
        name: "FFF0 (OBDLink CX and most clones)",
        service: uuid16(0xFFF0),
        notify: uuid16(0xFFF1),
        write: uuid16(0xFFF2),
    },
    KnownLayout {
        name: "18F0 (vLinker)",
        service: uuid16(0x18F0),
        notify: uuid16(0x2AF0),
        write: uuid16(0x2AF1),
    },
    KnownLayout {
        name: "FFE0 (HM-10 and CC254x modules)",
        service: uuid16(0xFFE0),
        notify: uuid16(0xFFE1),
        write: uuid16(0xFFE1),
    },
    KnownLayout {
        name: "FEE7 (XTOOL A30 family)",
        service: uuid16(0xFEE7),
        notify: uuid16(0x36F6),
        write: uuid16(0x36F5),
    },
    KnownLayout {
        name: "Nordic UART",
        service: Uuid::from_u128(0x6E400001_B5A3_F393_E0A9_E50E24DCCA9E),
        notify: Uuid::from_u128(0x6E400003_B5A3_F393_E0A9_E50E24DCCA9E),
        write: Uuid::from_u128(0x6E400002_B5A3_F393_E0A9_E50E24DCCA9E),
    },
    KnownLayout {
        name: "Microchip transparent UART",
        service: Uuid::from_u128(0x49535343_FE7D_4AE5_8FA9_9FAFD205E455),
        notify: Uuid::from_u128(0x49535343_1E4D_4BD9_BA61_23C647249616),
        write: Uuid::from_u128(0x49535343_8841_43F4_A8D4_ECBE34729BB3),
    },
];

const SKIPPED_SIG_SERVICES: &[u16] = &[0x1800, 0x1801, 0x180A, 0x180F];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharProps {
    pub notify: bool,
    pub indicate: bool,
    pub write: bool,
    pub write_without_response: bool,
}

impl CharProps {
    pub fn can_notify(&self) -> bool {
        self.notify || self.indicate
    }
    pub fn can_write(&self) -> bool {
        self.write || self.write_without_response
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GattChar {
    pub uuid: Uuid,
    pub props: CharProps,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GattService {
    pub uuid: Uuid,
    pub chars: Vec<GattChar>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChosenLayout {
    pub name: String,
    pub service: Uuid,
    pub notify: Uuid,
    pub write: Uuid,
    pub write_with_response: bool,
}

fn find(service: &GattService, uuid: Uuid) -> Option<&GattChar> {
    service.chars.iter().find(|c| c.uuid == uuid)
}

fn chosen(
    name: String,
    service: &GattService,
    notify: &GattChar,
    write: &GattChar,
) -> ChosenLayout {
    ChosenLayout {
        name,
        service: service.uuid,
        notify: notify.uuid,
        write: write.uuid,
        write_with_response: !write.props.write_without_response,
    }
}

pub fn choose_layout(services: &[GattService]) -> Result<ChosenLayout, String> {
    for known in KNOWN_LAYOUTS {
        let Some(service) = services.iter().find(|s| s.uuid == known.service) else {
            continue;
        };
        if let (Some(n), Some(w)) = (find(service, known.notify), find(service, known.write))
            && n.props.can_notify()
            && w.props.can_write()
        {
            return Ok(chosen(known.name.to_string(), service, n, w));
        }
    }
    for service in services {
        if is_base16(service.uuid).is_some_and(|s| SKIPPED_SIG_SERVICES.contains(&s)) {
            continue;
        }
        let notifiers: Vec<&GattChar> = service
            .chars
            .iter()
            .filter(|c| c.props.can_notify())
            .collect();
        let writers: Vec<&GattChar> = service
            .chars
            .iter()
            .filter(|c| c.props.can_write())
            .collect();
        if notifiers.len() == 1 && writers.len() == 1 {
            return Ok(chosen(
                format!("generic service {}", service.uuid),
                service,
                notifiers[0],
                writers[0],
            ));
        }
    }
    let seen: Vec<String> = services.iter().map(|s| s.uuid.to_string()).collect();
    Err(format!(
        "no serial style service found; tried {} and any service with one notify and one write characteristic; device has [{}]",
        KNOWN_LAYOUTS
            .iter()
            .map(|k| k.name)
            .collect::<Vec<_>>()
            .join(", "),
        seen.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(short: u16, notify: bool, write: bool) -> GattChar {
        GattChar {
            uuid: uuid16(short),
            props: CharProps {
                notify,
                write,
                ..Default::default()
            },
        }
    }

    fn svc(short: u16, chars: Vec<GattChar>) -> GattService {
        GattService {
            uuid: uuid16(short),
            chars,
        }
    }

    #[test]
    fn uuid16_expands_to_the_bluetooth_base() {
        assert_eq!(
            uuid16(0xFFF0).to_string(),
            "0000fff0-0000-1000-8000-00805f9b34fb"
        );
        assert_eq!(is_base16(uuid16(0x18F0)), Some(0x18F0));
    }

    #[test]
    fn picks_fff0_layout() {
        let services = vec![
            svc(0x1800, vec![ch(0x2A00, false, false)]),
            svc(
                0xFFF0,
                vec![ch(0xFFF1, true, false), ch(0xFFF2, false, true)],
            ),
        ];
        let l = choose_layout(&services).unwrap();
        assert_eq!(l.notify, uuid16(0xFFF1));
        assert_eq!(l.write, uuid16(0xFFF2));
    }

    #[test]
    fn picks_vlinker_layout() {
        let services = vec![svc(
            0x18F0,
            vec![ch(0x2AF0, true, false), ch(0x2AF1, false, true)],
        )];
        let l = choose_layout(&services).unwrap();
        assert!(l.name.contains("vLinker"));
        assert_eq!(l.notify, uuid16(0x2AF0));
        assert_eq!(l.write, uuid16(0x2AF1));
    }

    #[test]
    fn picks_the_xtool_fee7_layout() {
        let services = vec![
            svc(0x1800, vec![ch(0x2A00, false, false)]),
            svc(
                0xFEE7,
                vec![ch(0x36F5, false, true), ch(0x36F6, true, false)],
            ),
        ];
        let l = choose_layout(&services).unwrap();
        assert!(l.name.contains("XTOOL"), "{}", l.name);
        assert_eq!(l.write, uuid16(0x36F5));
        assert_eq!(l.notify, uuid16(0x36F6));
        assert_eq!(
            l.write.to_string(),
            "000036f5-0000-1000-8000-00805f9b34fb"
        );
    }

    #[test]
    fn picks_ffe0_single_characteristic() {
        let services = vec![svc(0xFFE0, vec![ch(0xFFE1, true, true)])];
        let l = choose_layout(&services).unwrap();
        assert_eq!(l.notify, l.write);
    }

    #[test]
    fn falls_back_to_generic_service_and_skips_sig_services() {
        let services = vec![
            svc(
                0x180A,
                vec![ch(0x2A29, true, false), ch(0x2A24, false, true)],
            ),
            svc(
                0xABC0,
                vec![ch(0xABC1, true, false), ch(0xABC2, false, true)],
            ),
        ];
        let l = choose_layout(&services).unwrap();
        assert_eq!(l.service, uuid16(0xABC0));
    }

    #[test]
    fn unknown_device_names_what_was_tried() {
        let services = vec![svc(0x180F, vec![ch(0x2A19, true, false)])];
        let e = choose_layout(&services).unwrap_err();
        assert!(e.contains("FFF0"));
        assert!(e.contains("vLinker"));
        assert!(e.contains("0000180f"));
    }
}
