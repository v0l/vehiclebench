use crate::client::{
    KwpDtc, SID_READ_DTC_BY_STATUS, SID_READ_ECU_ID, SID_READ_LOCAL_ID, SID_TESTER_PRESENT,
    parse_dtcs_by_status,
};
use crate::error::KwpError;

pub const ECU_ID_OPTIONS: &[(u8, &str)] = &[
    (0x90, "VIN"),
    (0x91, "vehicleManufacturerECUHardwareNumber"),
    (0x92, "systemSupplierECUHardwareNumber"),
    (0x93, "systemSupplierECUHardwareVersionNumber"),
    (0x94, "systemSupplierECUSoftwareNumber"),
    (0x95, "systemSupplierECUSoftwareVersionNumber"),
    (0x96, "exhaustRegulationOrTypeApprovalNumber"),
    (0x97, "systemNameOrEngineType"),
    (0x98, "repairShopCodeOrTesterSerialNumber"),
    (0x99, "programmingDate"),
];

pub fn ecu_id_name(option: u8) -> Option<&'static str> {
    ECU_ID_OPTIONS
        .iter()
        .find(|(o, _)| *o == option)
        .map(|(_, n)| *n)
}

fn echoed(service: u8, id: u8, body: Vec<u8>) -> Result<Vec<u8>, KwpError> {
    match body.split_first() {
        Some((&got, rest)) if got == id => Ok(rest.to_vec()),
        _ => Err(KwpError::WrongReply { service, got: body }),
    }
}

pub const KWP_WRITE_SERVICES: &[u8] = &[
    0x14, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x34, 0x35, 0x36, 0x37, 0x3B, 0x3D,
];

pub fn refuse_writes(data: &[u8]) -> Result<(), KwpError> {
    match data.first() {
        Some(&service) if KWP_WRITE_SERVICES.contains(&service) => {
            Err(KwpError::WriteNotAllowed { service })
        }
        _ => Ok(()),
    }
}

pub trait KwpService {
    fn request_write(&mut self, data: &[u8]) -> Result<Vec<u8>, KwpError>;
    fn ecu(&self) -> u8;
    fn pending_seen(&self) -> usize;
    fn describe(&self) -> String;

    fn request(&mut self, data: &[u8]) -> Result<Vec<u8>, KwpError> {
        refuse_writes(data)?;
        self.request_write(data)
    }

    fn tester_present(&mut self) -> Result<(), KwpError> {
        self.request(&[SID_TESTER_PRESENT, 0x01]).map(|_| ())
    }

    fn read_ecu_identification(&mut self, option: u8) -> Result<Vec<u8>, KwpError> {
        let body = self.request(&[SID_READ_ECU_ID, option])?;
        echoed(SID_READ_ECU_ID, option, body)
    }

    fn read_local_identifier(&mut self, local_id: u8) -> Result<Vec<u8>, KwpError> {
        let body = self.request(&[SID_READ_LOCAL_ID, local_id])?;
        echoed(SID_READ_LOCAL_ID, local_id, body)
    }

    fn read_dtcs_by_status(&mut self, status: u8, group: u16) -> Result<Vec<KwpDtc>, KwpError> {
        let g = group.to_be_bytes();
        let body = self.request(&[SID_READ_DTC_BY_STATUS, status, g[0], g[1]])?;
        parse_dtcs_by_status(&body)
    }
}
