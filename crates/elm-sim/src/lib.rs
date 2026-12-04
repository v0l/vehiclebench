mod can_ecu;
mod car;
mod engine;
mod profile;
mod replay;
mod server;
mod uds_ecu;

pub use can_ecu::{CanEcuHandle, ecu_config, serve_can};
pub use car::{
    Bus, Car, SIM_CALIBRATION_IDS, SIM_CVNS, SIM_VIN, SharedKlineEcu, SimFreeze, sim_freeze,
    sim_legacy_tests, sim_tests,
};
pub use engine::{Chunk, Engine};
pub use profile::{PROFILE_NAMES, Profile, StnInfo};
pub use replay::{Replay, ReplayEntry, serve_replay};
pub use server::{
    SharedCar, SimHandle, serve, serve_listener, serve_replay_listener, serve_tcp, spawn,
    spawn_network, spawn_replay, tcp_link,
};
pub use uds_ecu::{SIM_ECU_SERIAL, SIM_SPARE_PART, SIM_SUPPLIER_SW_VERSION, SimDtc, UdsEcu};

pub const BUS_NAMES: &[&str] = &["can11", "can29", "iso9141", "kwp-5baud", "kwp-fast", "none"];

pub fn bus_by_name(name: &str) -> Option<Bus> {
    Some(match name {
        "can11" => Bus::Can11,
        "can29" => Bus::Can29,
        "iso9141" => Bus::Iso9141,
        "kwp-5baud" => Bus::Kwp5Baud,
        "kwp-fast" => Bus::KwpFast,
        "none" => Bus::Absent,
        _ => return None,
    })
}
