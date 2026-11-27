mod car;
mod engine;
mod profile;
mod server;

pub use car::{Bus, Car, SIM_CALIBRATION_IDS, SIM_CVNS, SIM_VIN};
pub use engine::{Chunk, Engine};
pub use profile::{PROFILE_NAMES, Profile, StnInfo};
pub use server::{SharedCar, SimHandle, serve, serve_listener, serve_tcp, spawn};

pub fn bus_by_name(name: &str) -> Option<Bus> {
    Some(match name {
        "can11" => Bus::Can11,
        "can29" => Bus::Can29,
        "iso9141" => Bus::Iso9141,
        "none" => Bus::Absent,
        _ => return None,
    })
}
