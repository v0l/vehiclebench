use crate::config::{ConfigError, NetworkFile, parse};

pub struct Shipped {
    pub name: &'static str,
    pub file: &'static str,
    pub text: &'static str,
}

pub const SHIPPED: &[Shipped] = &[
    Shipped {
        name: "petrol",
        file: "data/sim/petrol.toml",
        text: include_str!("../../../data/sim/petrol.toml"),
    },
    Shipped {
        name: "ev",
        file: "data/sim/ev.toml",
        text: include_str!("../../../data/sim/ev.toml"),
    },
    Shipped {
        name: "car29",
        file: "data/sim/car29.toml",
        text: include_str!("../../../data/sim/car29.toml"),
    },
    Shipped {
        name: "kia-egmp",
        file: "data/sim/kia-egmp.toml",
        text: include_str!("../../../data/sim/kia-egmp.toml"),
    },
    Shipped {
        name: "vw-meb",
        file: "data/sim/vw-meb.toml",
        text: include_str!("../../../data/sim/vw-meb.toml"),
    },
    Shipped {
        name: "pull",
        file: "data/sim/pull.toml",
        text: include_str!("../../../data/sim/pull.toml"),
    },
    Shipped {
        name: "workshop",
        file: "data/sim/workshop.toml",
        text: include_str!("../../../data/sim/workshop.toml"),
    },
    Shipped {
        name: "flash",
        file: "data/sim/flash.toml",
        text: include_str!("../../../data/sim/flash.toml"),
    },
    Shipped {
        name: "coding",
        file: "data/sim/coding.toml",
        text: include_str!("../../../data/sim/coding.toml"),
    },
];

pub fn shipped(name: &str) -> Option<&'static Shipped> {
    SHIPPED.iter().find(|s| s.name == name)
}

pub fn resolve(spec: &str) -> Result<NetworkFile, Vec<ConfigError>> {
    if let Some(s) = shipped(spec) {
        return parse(s.text);
    }
    crate::config::load(std::path::Path::new(spec))
}
