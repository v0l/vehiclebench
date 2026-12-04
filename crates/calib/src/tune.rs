use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::access::{SwitchState, read_switch};
use crate::checksum;
use crate::limits::LimitSet;
use crate::model::Definition;
use crate::safety::{MapChange, Rule, review};

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EcuIdentity {
    pub hardware: String,
    pub software: String,
    pub vin: String,
}

impl EcuIdentity {
    fn folder(&self) -> Result<String, Error> {
        let parts = [&self.hardware, &self.software, &self.vin];
        if parts.iter().any(|p| p.trim().is_empty()) {
            return Err(Error::refused(
                "ECU",
                Rule::Identity,
                "a backup needs the hardware number, the software number and the VIN",
            ));
        }
        Ok(parts
            .iter()
            .map(|p| {
                p.trim()
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '.' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("_"))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StockBackup {
    pub identity: EcuIdentity,
    pub sha256: String,
    pub size: usize,
}

pub struct BackupStore {
    root: PathBuf,
}

fn io(path: &Path, e: std::io::Error) -> Error {
    Error::Io(format!("{}: {e}", path.display()))
}

impl BackupStore {
    pub fn new(root: impl Into<PathBuf>) -> BackupStore {
        BackupStore { root: root.into() }
    }

    fn dir(&self, identity: &EcuIdentity) -> Result<PathBuf, Error> {
        Ok(self.root.join(identity.folder()?))
    }

    pub fn save(&self, identity: &EcuIdentity, image: &[u8]) -> Result<StockBackup, Error> {
        let dir = self.dir(identity)?;
        std::fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
        let bin = dir.join("stock.bin");
        if bin.exists() {
            let (backup, old) = self.load(identity)?;
            if old != image {
                return Err(Error::refused(
                    "ECU",
                    Rule::Backup,
                    format!(
                        "a different stock image for this ECU is already kept at {}; it is never replaced",
                        bin.display()
                    ),
                ));
            }
            return Ok(backup);
        }
        let backup = StockBackup {
            identity: identity.clone(),
            sha256: sha256(image),
            size: image.len(),
        };
        let meta = toml::to_string(&backup).map_err(|e| Error::Toml(e.to_string()))?;
        std::fs::write(&bin, image).map_err(|e| io(&bin, e))?;
        let path = dir.join("backup.toml");
        std::fs::write(&path, meta).map_err(|e| io(&path, e))?;
        Ok(backup)
    }

    pub fn load(&self, identity: &EcuIdentity) -> Result<(StockBackup, Vec<u8>), Error> {
        let dir = self.dir(identity)?;
        let missing = || {
            Error::refused(
                "ECU",
                Rule::Backup,
                format!(
                    "no stock image of hardware {} software {} VIN {} is on disk; read the full stock image first",
                    identity.hardware, identity.software, identity.vin
                ),
            )
        };
        let meta = std::fs::read_to_string(dir.join("backup.toml")).map_err(|_| missing())?;
        let image = std::fs::read(dir.join("stock.bin")).map_err(|_| missing())?;
        let backup: StockBackup = toml::from_str(&meta).map_err(|e| Error::Toml(e.to_string()))?;
        if backup.identity != *identity {
            return Err(Error::refused(
                "ECU",
                Rule::Identity,
                format!(
                    "the backup on disk records {:?}, the ECU reports {identity:?}",
                    backup.identity
                ),
            ));
        }
        let hash = sha256(&image);
        if hash != backup.sha256 || image.len() != backup.size {
            return Err(Error::refused(
                "ECU",
                Rule::Backup,
                format!(
                    "the stock image on disk hashes to {hash}, its record says {}; it is damaged",
                    backup.sha256
                ),
            ));
        }
        Ok((backup, image))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwitchRecord {
    pub name: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TuneRecord {
    pub base: EcuIdentity,
    pub base_sha256: String,
    pub definition_sha256: String,
    pub image_sha256: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmations: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub switches: Vec<SwitchRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<MapChange>,
}

impl TuneRecord {
    pub fn to_toml(&self) -> Result<String, Error> {
        toml::to_string(self).map_err(|e| Error::Toml(e.to_string()))
    }

    pub fn from_toml(text: &str) -> Result<TuneRecord, Error> {
        toml::from_str(text).map_err(|e| Error::Toml(e.to_string()))
    }
}

fn definition_hash(def: &Definition) -> Result<String, Error> {
    Ok(sha256(def.to_toml()?.as_bytes()))
}

fn state(s: &SwitchState) -> String {
    match s {
        SwitchState::On => "on".into(),
        SwitchState::Off => "off".into(),
        SwitchState::Unknown(bytes) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
    }
}

pub fn save_tune(
    def: &Definition,
    limits: &LimitSet,
    backup: &StockBackup,
    stock: &[u8],
    new: &mut [u8],
    confirmations: &[String],
) -> Result<TuneRecord, Error> {
    if sha256(stock) != backup.sha256 {
        return Err(Error::refused(
            "ECU",
            Rule::Backup,
            "the base image is not the stock image kept for this ECU",
        ));
    }
    let r = review(def, limits, stock, new)?;
    r.check(confirmations)?;
    if !def.checksums.is_empty() {
        checksum::fix(def, new)?;
    }
    let mut switches = Vec::new();
    for s in &def.switches {
        let (a, b) = (
            read_switch(def, stock, &s.name)?,
            read_switch(def, new, &s.name)?,
        );
        if a != b {
            switches.push(SwitchRecord {
                name: s.name.clone(),
                state: state(&b),
            });
        }
    }
    let wanted = r.needed_confirmations();
    Ok(TuneRecord {
        base: backup.identity.clone(),
        base_sha256: backup.sha256.clone(),
        definition_sha256: definition_hash(def)?,
        image_sha256: sha256(new),
        confirmations: confirmations
            .iter()
            .map(|c| c.trim().to_string())
            .filter(|c| wanted.contains(c))
            .collect(),
        switches,
        changes: r.changes,
    })
}

pub fn check_flash(
    def: &Definition,
    limits: &LimitSet,
    store: &BackupStore,
    ecu: &EcuIdentity,
    tune: &TuneRecord,
    image: &[u8],
) -> Result<StockBackup, Error> {
    if tune.base.hardware != ecu.hardware || tune.base.software != ecu.software {
        return Err(Error::refused(
            "ECU",
            Rule::Identity,
            format!(
                "the tune is for hardware {} software {}, the ECU reports hardware {} software {}",
                tune.base.hardware, tune.base.software, ecu.hardware, ecu.software
            ),
        ));
    }
    let (backup, stock) = store.load(ecu)?;
    if backup.sha256 != tune.base_sha256 {
        return Err(Error::refused(
            "ECU",
            Rule::Identity,
            format!(
                "the tune was made from an image hashing to {}, the stock backup of this ECU hashes to {}",
                tune.base_sha256, backup.sha256
            ),
        ));
    }
    if definition_hash(def)? != tune.definition_sha256 {
        return Err(Error::refused(
            "definition",
            Rule::Identity,
            "the definition changed since the tune was saved; review and save the tune again",
        ));
    }
    if sha256(image) != tune.image_sha256 {
        return Err(Error::refused(
            "image",
            Rule::Identity,
            "the image is not the one recorded when the tune was saved",
        ));
    }
    checksum::verify(def, &stock).map_err(|e| match e {
        Error::Refused { detail, .. } => Error::refused(
            "stock image",
            Rule::Checksum,
            format!("the stock image does not verify, so its checksum layout is wrong: {detail}"),
        ),
        other => other,
    })?;
    checksum::verify(def, image)?;
    review(def, limits, &stock, image)?.check(&tune.confirmations)?;
    Ok(backup)
}
