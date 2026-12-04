use crate::profile::{Profile, Source, decode_did};

pub trait Reader {
    fn read_pid(&mut self, pid: u8) -> Option<f64>;
    fn read_did(&mut self, did: u16) -> Option<Vec<u8>>;
}

pub fn sample(profile: &Profile, reader: &mut dyn Reader) -> Vec<Option<f64>> {
    profile
        .channels
        .iter()
        .map(|c| match &c.source {
            Source::Pid(p) => reader.read_pid(*p),
            s @ Source::Did { id, .. } => {
                reader.read_did(*id).and_then(|data| decode_did(s, &data))
            }
        })
        .collect()
}
