use std::fmt;

pub const OBD_CLEAR: &str = "obd_clear";
pub const UDS_CLEAR: &str = "uds_clear";
pub const UDS_ROUTINE: &str = "uds_routine";
pub const UDS_WRITE_DID: &str = "uds_write_did";
pub const UDS_FLASH: &str = "uds_flash";
pub const FUNCTION_IDS: &[&str] = &[OBD_CLEAR, UDS_CLEAR, UDS_ROUTINE, UDS_WRITE_DID, UDS_FLASH];

pub const SID_OBD_CLEAR: u8 = 0x04;
pub const SID_UDS_CLEAR: u8 = 0x14;
pub const SID_ROUTINE_CONTROL: u8 = 0x31;
pub const SID_WRITE_DID: u8 = 0x2E;
pub const SID_REQUEST_DOWNLOAD: u8 = 0x34;

pub const ROUTINE_START: u8 = 0x01;
pub const ROUTINE_STOP: u8 = 0x02;
pub const ROUTINE_RESULTS: u8 = 0x03;

pub const SESSION_DEFAULT: u8 = 0x01;
pub const SESSION_EXTENDED: u8 = 0x03;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Function {
    ObdClear,
    UdsClear {
        group: u32,
    },
    UdsRoutine {
        control: u8,
        routine: u16,
        data: Vec<u8>,
        session: u8,
    },
    UdsWriteDid {
        did: u16,
        data: Vec<u8>,
        session: u8,
    },
    UdsFlash {
        family: String,
        start: u32,
        size: u32,
        session: u8,
    },
}

impl Function {
    pub fn routine_start(routine: u16, data: Vec<u8>) -> Self {
        Function::UdsRoutine {
            control: ROUTINE_START,
            routine,
            data,
            session: SESSION_EXTENDED,
        }
    }

    pub fn write_did(did: u16, data: Vec<u8>) -> Self {
        Function::UdsWriteDid {
            did,
            data,
            session: SESSION_EXTENDED,
        }
    }

    pub fn id(&self) -> &'static str {
        match self {
            Function::ObdClear => OBD_CLEAR,
            Function::UdsClear { .. } => UDS_CLEAR,
            Function::UdsRoutine { .. } => UDS_ROUTINE,
            Function::UdsWriteDid { .. } => UDS_WRITE_DID,
            Function::UdsFlash { .. } => UDS_FLASH,
        }
    }

    pub fn service(&self) -> u8 {
        match self {
            Function::ObdClear => SID_OBD_CLEAR,
            Function::UdsClear { .. } => SID_UDS_CLEAR,
            Function::UdsRoutine { .. } => SID_ROUTINE_CONTROL,
            Function::UdsWriteDid { .. } => SID_WRITE_DID,
            Function::UdsFlash { .. } => SID_REQUEST_DOWNLOAD,
        }
    }

    pub fn request(&self) -> Vec<u8> {
        match self {
            Function::ObdClear => vec![SID_OBD_CLEAR],
            Function::UdsClear { group } => {
                let g = group.to_be_bytes();
                vec![SID_UDS_CLEAR, g[1], g[2], g[3]]
            }
            Function::UdsRoutine {
                control,
                routine,
                data,
                ..
            } => {
                let r = routine.to_be_bytes();
                let mut out = vec![SID_ROUTINE_CONTROL, *control, r[0], r[1]];
                out.extend_from_slice(data);
                out
            }
            Function::UdsWriteDid { did, data, .. } => {
                let d = did.to_be_bytes();
                let mut out = vec![SID_WRITE_DID, d[0], d[1]];
                out.extend_from_slice(data);
                out
            }
            Function::UdsFlash { start, size, .. } => {
                let mut out = vec![SID_REQUEST_DOWNLOAD, 0x00, 0x44];
                out.extend_from_slice(&start.to_be_bytes());
                out.extend_from_slice(&size.to_be_bytes());
                out
            }
        }
    }

    pub fn sessions(&self) -> Vec<u8> {
        match self {
            Function::ObdClear => Vec::new(),
            Function::UdsClear { .. } => vec![SESSION_DEFAULT, SESSION_EXTENDED],
            Function::UdsRoutine { session, .. }
            | Function::UdsWriteDid { session, .. }
            | Function::UdsFlash { session, .. } => {
                vec![*session]
            }
        }
    }

    pub fn confirmed_by(&self, reply: &[u8]) -> bool {
        let Some((&sid, body)) = reply.split_first() else {
            return false;
        };
        if sid != self.service() | 0x40 {
            return false;
        }
        match self {
            Function::ObdClear | Function::UdsClear { .. } => body.is_empty(),
            Function::UdsRoutine {
                control, routine, ..
            } => {
                let r = routine.to_be_bytes();
                body.starts_with(&[*control, r[0], r[1]])
            }
            Function::UdsWriteDid { did, .. } => body == did.to_be_bytes(),
            Function::UdsFlash { .. } => !body.is_empty(),
        }
    }

    pub fn title(&self) -> String {
        match self {
            Function::ObdClear => "clear trouble codes (OBD mode 04)".into(),
            Function::UdsClear { group } => {
                format!("clear diagnostic information, group {group:06X} (UDS 14)")
            }
            Function::UdsRoutine {
                control, routine, ..
            } => format!("routine control {control:02X} of routine {routine:04X} (UDS 31)"),
            Function::UdsWriteDid { did, .. } => {
                format!("write data identifier {did:04X} (UDS 2E)")
            }
            Function::UdsFlash {
                family,
                start,
                size,
                ..
            } => format!(
                "flash {size} bytes at {start:08X} of a {family} control unit (UDS 31, 34, 36, 37)"
            ),
        }
    }

    pub fn loses(&self) -> Vec<&'static str> {
        match self {
            Function::ObdClear | Function::UdsClear { .. } => vec![
                "stored and pending trouble codes",
                "freeze frame data",
                "readiness monitors are reset to not complete; a full drive cycle is needed before they run again",
                "oxygen sensor and on board monitor test results",
            ],
            Function::UdsRoutine { .. } => vec![
                "whatever the routine changes in the control unit; no routine is shipped, check its effect in the maker's documents",
            ],
            Function::UdsWriteDid { .. } => {
                vec!["the value stored under this identifier is overwritten"]
            }
            Function::UdsFlash { .. } => vec![
                "the calibration in the control unit is erased and replaced; until the write is checked the engine may not start",
            ],
        }
    }
    pub fn keeps(&self) -> Vec<&'static str> {
        match self {
            Function::ObdClear | Function::UdsClear { .. } => {
                vec!["permanent codes stay until the car clears them itself"]
            }
            Function::UdsFlash { .. } => vec![
                "the stock image read from this control unit is kept on disk, and can be written back",
            ],
            _ => Vec::new(),
        }
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.title())
    }
}
