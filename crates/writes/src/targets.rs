use elm::{CanObd, EcuId, Elm, ElmError, Fault, HeaderFormat, ObdReads};
use isotp::{CanId, Retarget, Transport};
use link::Link;
use uds::{DID_ACTIVE_SESSION, UdsClient, UdsError};

use crate::function::SID_OBD_CLEAR;
use crate::gate::{Sent, WriteTarget};

pub const DID_CONTROL_MODULE_VOLTAGE: u16 = 0xF442;

pub fn response_id(ecu: CanId) -> Option<CanId> {
    let raw = ecu.raw();
    if !ecu.is_extended() {
        return (0x7E0..=0x7E7)
            .contains(&raw)
            .then(|| CanId::standard(raw + 8));
    }
    if raw & 0xFFFF_0000 == 0x18DA_0000 {
        let target = (raw >> 8) & 0xFF;
        let source = raw & 0xFF;
        return Some(CanId::extended(0x18DA_0000 | (source << 8) | target));
    }
    None
}

pub fn request_id(answers_from: CanId) -> Option<CanId> {
    let raw = answers_from.raw();
    if !answers_from.is_extended() {
        return (0x7E8..=0x7EF)
            .contains(&raw)
            .then(|| CanId::standard(raw - 8));
    }
    response_id(answers_from)
}

pub fn request_id_of(ecu: &EcuId) -> Option<CanId> {
    match ecu {
        EcuId::Can(raw) if *raw > 0x7FF => request_id(CanId::extended(*raw)),
        EcuId::Can(raw) => request_id(CanId::standard(*raw)),
        _ => None,
    }
}

fn elm_err(e: ElmError) -> String {
    e.to_string()
}

pub struct ObdTarget<'a, L: Link> {
    elm: &'a mut Elm<L>,
    ecu: CanId,
    answers_from: CanId,
}

impl<'a, L: Link> ObdTarget<'a, L> {
    pub fn new(elm: &'a mut Elm<L>, ecu: CanId) -> Result<Self, String> {
        let format = elm.header_format();
        let fits = match format {
            HeaderFormat::Can11 => !ecu.is_extended(),
            HeaderFormat::Can29 => ecu.is_extended(),
            HeaderFormat::None | HeaderFormat::Legacy => {
                return Err(
                    "on a K-line or J1850 car a clear goes to every control unit at once, so this build sends it only on CAN, where one control unit is addressed"
                        .into(),
                );
            }
        };
        if !fits {
            return Err(format!(
                "{ecu} is not an address on this car's CAN bus ({})",
                elm.protocol().map(|p| p.to_string()).unwrap_or_default()
            ));
        }
        let answers_from = response_id(ecu).ok_or_else(|| {
            format!("{ecu} is not an OBD control unit address (7E0 to 7E7, or 18DAxxF1)")
        })?;
        Ok(ObdTarget {
            elm,
            ecu,
            answers_from,
        })
    }

    fn header(&mut self, id: CanId) -> Result<(), String> {
        let mut cmds = Vec::new();
        if id.is_extended() {
            cmds.push(format!("ATCP{:02X}", (id.raw() >> 24) & 0x1F));
            cmds.push(format!("ATSH{:06X}", id.raw() & 0xFF_FFFF));
        } else {
            cmds.push(format!("ATSH{:03X}", id.raw()));
        }
        for cmd in cmds {
            let reply = self.elm.command(&cmd).map_err(elm_err)?;
            if !reply.is_ok() {
                return Err(format!("{cmd} answered {}", reply.text()));
            }
        }
        Ok(())
    }

    fn functional(&self) -> CanId {
        if self.ecu.is_extended() {
            CanId::extended(0x18DB_33F1)
        } else {
            CanId::standard(0x7DF)
        }
    }
}

impl<L: Link> WriteTarget for ObdTarget<'_, L> {
    fn ecu(&self) -> CanId {
        self.ecu
    }

    fn battery_volts(&mut self) -> Result<f32, String> {
        self.elm.battery_volts().map_err(elm_err)
    }

    fn active_session(&mut self) -> Result<u8, String> {
        Err("OBD mode 04 has no session".into())
    }

    fn send(&mut self, request: &[u8]) -> Result<Sent, String> {
        self.header(self.ecu)?;
        let result = self.elm.request_write(request);
        let restore = self.header(self.functional());
        let messages = match result {
            Ok(m) => m,
            Err(ElmError::Adapter {
                fault: Fault::NoData,
                ..
            })
            | Err(ElmError::Timeout { .. }) => return Ok(Sent::Nothing),
            Err(e) => return Err(elm_err(e)),
        };
        restore?;
        let want = EcuId::Can(self.answers_from.raw());
        let mine: Vec<Vec<u8>> = messages
            .into_iter()
            .filter(|m| m.ecu == want)
            .map(|m| m.payload)
            .collect();
        let pick = mine
            .iter()
            .find(|p| p.first() == Some(&(SID_OBD_CLEAR | 0x40)) || p.first() == Some(&0x7F))
            .or(mine.first());
        Ok(match pick {
            Some(p) => Sent::Reply {
                from: self.answers_from.to_string(),
                payload: p.clone(),
            },
            None => Sent::Nothing,
        })
    }
}

pub type Battery<T> = fn(&mut UdsClient<T>) -> Result<f32, String>;

pub struct ObdCanTarget<'a, T: Retarget> {
    obd: &'a mut CanObd<T>,
    ecu: CanId,
    answers_from: CanId,
}

impl<'a, T: Retarget> ObdCanTarget<'a, T> {
    pub fn new(obd: &'a mut CanObd<T>, ecu: CanId) -> Result<Self, String> {
        let format = obd.header_format();
        let fits = match format {
            HeaderFormat::Can11 => !ecu.is_extended(),
            HeaderFormat::Can29 => ecu.is_extended(),
            HeaderFormat::None | HeaderFormat::Legacy => false,
        };
        if !fits {
            return Err(format!(
                "{ecu} is not an address on this car's CAN bus ({})",
                obd.protocol()
            ));
        }
        let answers_from = response_id(ecu).ok_or_else(|| {
            format!("{ecu} is not an OBD control unit address (7E0 to 7E7, or 18DAxxF1)")
        })?;
        Ok(ObdCanTarget {
            obd,
            ecu,
            answers_from,
        })
    }
}

impl<T: Retarget> WriteTarget for ObdCanTarget<'_, T> {
    fn ecu(&self) -> CanId {
        self.ecu
    }

    fn battery_volts(&mut self) -> Result<f32, String> {
        self.obd.battery_volts().map_err(elm_err)
    }

    fn active_session(&mut self) -> Result<u8, String> {
        Err("OBD mode 04 has no session".into())
    }

    fn send(&mut self, request: &[u8]) -> Result<Sent, String> {
        let answer = self
            .obd
            .physical_request(self.ecu, self.answers_from, request)
            .map_err(elm_err)?;
        Ok(match answer {
            Some(r) => Sent::Reply {
                from: r.from.to_string(),
                payload: r.payload,
            },
            None => Sent::Nothing,
        })
    }
}

enum Volts<T: Transport> {
    Read(Battery<T>),
    Known(Result<f32, String>),
}

pub struct UdsTarget<'a, T: Transport> {
    client: &'a mut UdsClient<T>,
    battery: Volts<T>,
}

pub fn ecu_battery<T: Transport>(client: &mut UdsClient<T>) -> Result<f32, String> {
    let v = client
        .read_did(DID_CONTROL_MODULE_VOLTAGE)
        .map_err(|e| format!("no adapter voltage on this link, and F442 from the ECU: {e}"))?;
    match v.as_slice() {
        [a, b] => Ok(f32::from(u16::from_be_bytes([*a, *b])) / 1000.0),
        other => Err(format!("F442 answered {} bytes, not 2", other.len())),
    }
}

pub fn adapter_battery<L: Link>(
    client: &mut UdsClient<elm::ElmTransport<L>>,
) -> Result<f32, String> {
    client
        .transport_mut()
        .elm_mut()
        .battery_volts()
        .map_err(elm_err)
}

impl<'a, L: Link> UdsTarget<'a, elm::ElmTransport<L>> {
    pub fn through_elm(client: &'a mut UdsClient<elm::ElmTransport<L>>) -> Self {
        UdsTarget {
            client,
            battery: Volts::Read(adapter_battery::<L>),
        }
    }
}

impl<'a, T: Transport> UdsTarget<'a, T> {
    pub fn new(client: &'a mut UdsClient<T>, battery: Battery<T>) -> Self {
        UdsTarget {
            client,
            battery: Volts::Read(battery),
        }
    }

    pub fn with_volts(client: &'a mut UdsClient<T>, volts: Result<f32, String>) -> Self {
        UdsTarget {
            client,
            battery: Volts::Known(volts),
        }
    }

    pub fn reading_voltage_from_the_ecu(client: &'a mut UdsClient<T>) -> Self {
        UdsTarget {
            client,
            battery: Volts::Read(ecu_battery::<T>),
        }
    }
}

impl<T: Transport> crate::coding::CodingTarget for UdsTarget<'_, T> {
    fn read(&mut self, did: u16) -> Result<Vec<u8>, String> {
        self.client.read_did(did).map_err(|e| e.to_string())
    }

    fn enter_session(&mut self, session: u8) -> Result<(), String> {
        self.client
            .session_control(session)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

impl<T: Transport> WriteTarget for UdsTarget<'_, T> {
    fn ecu(&self) -> CanId {
        self.client.target()
    }

    fn battery_volts(&mut self) -> Result<f32, String> {
        match &self.battery {
            Volts::Read(read) => read(self.client),
            Volts::Known(v) => v.clone(),
        }
    }

    fn active_session(&mut self) -> Result<u8, String> {
        let v = self
            .client
            .read_did(DID_ACTIVE_SESSION)
            .map_err(|e| format!("F186: {e}"))?;
        v.first()
            .copied()
            .ok_or_else(|| "F186 answered no data".into())
    }

    fn send(&mut self, request: &[u8]) -> Result<Sent, String> {
        let sid = request[0];
        match self.client.request_write(request) {
            Ok(body) => {
                let mut payload = vec![sid | 0x40];
                payload.extend(body);
                Ok(Sent::Reply {
                    from: response_id(self.client.target())
                        .unwrap_or(self.client.target())
                        .to_string(),
                    payload,
                })
            }
            Err(UdsError::Negative { ecu, service, code }) => Ok(Sent::Reply {
                from: ecu.to_string(),
                payload: vec![0x7F, service, code],
            }),
            Err(UdsError::WrongReply { ecu, got, .. }) => Ok(Sent::Reply {
                from: ecu.to_string(),
                payload: got,
            }),
            Err(UdsError::NoResponse { .. } | UdsError::PendingTooLong { .. }) => Ok(Sent::Nothing),
            Err(e) => Err(e.to_string()),
        }
    }
}
