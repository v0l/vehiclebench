use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::Pack;

struct MakePacks {
    paths: BTreeMap<String, PathBuf>,
    active: Option<Pack>,
}

fn make_cell() -> &'static Mutex<MakePacks> {
    static CELL: OnceLock<Mutex<MakePacks>> = OnceLock::new();
    CELL.get_or_init(|| {
        Mutex::new(MakePacks {
            paths: BTreeMap::new(),
            active: None,
        })
    })
}

static GENERIC_PACK: OnceLock<Mutex<Option<Pack>>> = OnceLock::new();

pub fn set_make_pack(pack: Pack) {
    let mut cell = make_cell().lock().unwrap();
    cell.active = Some(pack);
}

pub fn make_pack_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VEHICLEBENCH_DIR") {
        return PathBuf::from(dir).join("db");
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("vehiclebench"))
    }
    .unwrap_or_else(std::env::temp_dir);
    base.join("db")
}

pub fn make_pack_text(code: &str) -> Option<String> {
    let cell = make_cell().lock().unwrap();
    cell.active
        .as_ref()
        .and_then(|p| p.get_str(code).ok().flatten())
}

pub fn make_pack_len() -> usize {
    let cell = make_cell().lock().unwrap();
    cell.active.as_ref().map(|p| p.len()).unwrap_or(0)
}

pub fn make_pack_names() -> Vec<String> {
    let cell = make_cell().lock().unwrap();
    cell.paths.keys().cloned().collect()
}

pub fn set_active_make(name: &str) -> bool {
    if name.is_empty() {
        make_cell().lock().unwrap().active = None;
        return true;
    }
    let path = {
        let mut cell = make_cell().lock().unwrap();
        let lower = name.to_ascii_lowercase();
        let found = cell
            .paths
            .iter()
            .find(|(k, _)| k.to_ascii_lowercase() == lower)
            .map(|(k, p)| (k.clone(), p.clone()));
        match found {
            Some((k, p)) => {
                cell.paths.remove(&k);
                cell.paths.insert(name.to_string(), p.clone());
                p
            }
            None => return false,
        }
    };
    match Pack::open(&path) {
        Ok(pack) => {
            set_make_pack(pack);
            true
        }
        Err(_) => false,
    }
}

pub fn set_generic_pack(pack: Pack) {
    let cell = GENERIC_PACK.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = Some(pack);
}

pub fn generic_pack_text(code: &str) -> Option<String> {
    let cell = GENERIC_PACK.get_or_init(|| Mutex::new(None));
    let guard = cell.lock().unwrap();
    guard.as_ref().and_then(|p| p.get_str(code).ok().flatten())
}

fn make_name(stem: &str) -> String {
    let trimmed = stem.strip_prefix("DG_").unwrap_or(stem);
    trimmed
        .split_once('_')
        .map(|(make, _)| make.to_string())
        .unwrap_or_else(|| trimmed.to_string())
}

fn scan(dir: &Path, out: &mut BTreeMap<String, PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for f in entries.flatten() {
        let path = f.path();
        let Some(stem) = path.file_stem().and_then(|e| e.to_str()) else {
            continue;
        };
        if path.extension().and_then(|e| e.to_str()) != Some("vbdb") || stem == "generic" {
            continue;
        }
        let name = make_name(stem);
        out.entry(name).or_insert(path);
    }
}

pub fn load_packs() {
    let mut paths = BTreeMap::new();
    scan(&make_pack_dir(), &mut paths);
    let mut cell = make_cell().lock().unwrap();
    cell.paths = paths;

    let generic = make_pack_dir().join("generic.vbdb");
    if let Ok(pack) = Pack::open(&generic) {
        drop(cell);
        set_generic_pack(pack);
    }
}
