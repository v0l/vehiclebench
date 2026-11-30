use isotp::CanId;
use obd::Dtc;

use crate::config::{ModuleConfig, NetworkFile, parse_id};
use crate::ecu::EcuDtc;
use crate::module::{Gateway, Module};
use crate::net::{NodeId, Sim};
use crate::tester::Tester;
use crate::wire::Nanos;

pub struct Network {
    pub file: NetworkFile,
    pub sim: Sim,
    pub modules: Vec<(String, NodeId)>,
    pub gateways: Vec<(String, NodeId)>,
    pub tester_bus: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleInfo {
    pub name: String,
    pub kind: &'static str,
    pub bus: String,
    pub request: CanId,
    pub response: CanId,
    pub online: bool,
    pub dtcs: usize,
    pub session: u8,
}

fn gateway_routes(
    file: &NetworkFile,
    g: &ModuleConfig,
    sides: [usize; 2],
    tester: usize,
) -> [Vec<CanId>; 2] {
    let mut routes: [Vec<CanId>; 2] = [Vec::new(), Vec::new()];
    let gw = g.gateway.as_ref().expect("gateway module");
    for id in gw.forward.iter().filter_map(|t| parse_id(t)) {
        routes[0].push(id);
        routes[1].push(id);
    }
    if gw.diagnostics
        && let Some(t) = sides.iter().position(|s| *s == tester)
    {
        let far = sides[1 - t];
        for m in file.modules.iter().filter(|m| m.gateway.is_none()) {
            if file.bus_index(m.bus.as_deref()) != far {
                continue;
            }
            routes[t].push(m.request());
            if !routes[t].contains(&m.functional()) {
                routes[t].push(m.functional());
            }
            routes[1 - t].push(m.response());
        }
    }
    routes
}

impl Network {
    pub fn new(file: NetworkFile) -> Self {
        let seed = file.network.seed;
        let mut sim = Sim::new(&file.bus_configs(), seed);
        let tester_bus = file.tester_bus();
        let mut modules = Vec::new();
        let mut gateways = Vec::new();
        for (i, m) in file.modules.iter().enumerate() {
            let bus = file.bus_index(m.bus.as_deref());
            if let Some(g) = &m.gateway {
                let sides = [
                    file.bus_index(Some(&g.buses[0])),
                    file.bus_index(Some(&g.buses[1])),
                ];
                let routes = gateway_routes(&file, m, sides, tester_bus);
                let mut node = Gateway::new(&m.name, g, sides, routes);
                node.online = m.online;
                let id = sim.add_node(Box::new(node), &sides);
                gateways.push((m.name.clone(), id));
                continue;
            }
            let node = Module::new(m, bus, seed.wrapping_add(i as u64 * 104_729));
            let id = sim.add_node(Box::new(node), &[bus]);
            modules.push((m.name.clone(), id));
        }
        Network {
            file,
            sim,
            modules,
            gateways,
            tester_bus,
        }
    }

    pub fn now(&self) -> Nanos {
        self.sim.now()
    }

    pub fn add_tester(&mut self) -> NodeId {
        let mut t = Tester::new(self.tester_bus);
        if let Some(m) = self.file.modules.iter().find(|m| m.gateway.is_none()) {
            t.tp.padding = m.pad.then_some(m.padding);
        }
        self.sim.add_node(Box::new(t), &[self.tester_bus])
    }

    pub fn module_id(&self, name: &str) -> Option<NodeId> {
        self.modules
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, i)| *i)
    }

    pub fn module(&self, name: &str) -> Option<&Module> {
        self.sim.node::<Module>(self.module_id(name)?)
    }

    pub fn module_mut(&mut self, name: &str) -> Option<&mut Module> {
        let id = self.module_id(name)?;
        self.sim.node_mut::<Module>(id)
    }

    pub fn flash(&self, module: &str) -> Option<&crate::flash::Flash> {
        self.module(module)?.ecu.flash.as_ref()
    }

    pub fn flash_mut(&mut self, module: &str) -> Option<&mut crate::flash::Flash> {
        self.module_mut(module)?.ecu.flash.as_mut()
    }

    pub fn names(&self) -> Vec<String> {
        self.modules
            .iter()
            .chain(self.gateways.iter())
            .map(|(n, _)| n.clone())
            .collect()
    }

    pub fn set_online(&mut self, name: &str, on: bool) -> Result<(), String> {
        if let Some(id) = self.module_id(name) {
            self.sim.act::<Module>(id, |m, cx| m.set_online(cx, on));
            return Ok(());
        }
        if let Some((_, id)) = self.gateways.iter().find(|(n, _)| n == name) {
            let id = *id;
            if let Some(g) = self.sim.node_mut::<Gateway>(id) {
                g.online = on;
            }
            return Ok(());
        }
        Err(self.unknown(name))
    }

    fn unknown(&self, name: &str) -> String {
        format!(
            "no module {name:?}; modules are {}",
            self.names().join(", ")
        )
    }

    pub fn set_signal(
        &mut self,
        module: &str,
        signal: &str,
        value: Option<f64>,
    ) -> Result<(), String> {
        let unknown = self.unknown(module);
        let m = self.module_mut(module).ok_or(unknown)?;
        let s = &mut m.ecu.signals;
        if !s.has(signal) {
            return Err(format!(
                "{module} has no signal {signal:?}; it has {}",
                s.names().join(", ")
            ));
        }
        match value {
            Some(v) => s.set(signal, v),
            None => s.release(signal),
        };
        Ok(())
    }

    pub fn add_dtc(&mut self, module: &str, code: &str, status: u8) -> Result<(), String> {
        let dtc =
            Dtc::parse(code).ok_or_else(|| format!("{code:?} is not a code such as P0301"))?;
        let unknown = self.unknown(module);
        let m = self.module_mut(module).ok_or(unknown)?;
        match m.ecu.dtcs.iter_mut().find(|d| d.dtc == dtc) {
            Some(d) => d.status = status,
            None => m.ecu.dtcs.push(EcuDtc::new(dtc, status)),
        }
        Ok(())
    }

    pub fn clear_dtc(&mut self, module: &str, code: Option<&str>) -> Result<(), String> {
        let unknown = self.unknown(module);
        let dtc = match code {
            Some(c) => {
                Some(Dtc::parse(c).ok_or_else(|| format!("{c:?} is not a code such as P0301"))?)
            }
            None => None,
        };
        let m = self.module_mut(module).ok_or(unknown)?;
        m.ecu.dtcs.retain(|d| dtc.is_some_and(|x| x != d.dtc));
        Ok(())
    }

    pub fn info(&self) -> Vec<ModuleInfo> {
        let names = self.file.bus_names();
        self.file
            .modules
            .iter()
            .filter(|m| m.gateway.is_none())
            .filter_map(|m| {
                let node = self.module(&m.name)?;
                Some(ModuleInfo {
                    name: m.name.clone(),
                    kind: m.kind.name(),
                    bus: names[self.file.bus_index(m.bus.as_deref())].clone(),
                    request: m.request(),
                    response: m.response(),
                    online: node.online,
                    dtcs: node.ecu.dtcs.iter().filter(|d| d.status != 0).count(),
                    session: node.ecu.session,
                })
            })
            .collect()
    }

    pub fn tester(&self, id: NodeId) -> &Tester {
        self.sim.node::<Tester>(id).expect("tester")
    }

    pub fn functional(&mut self, tester: NodeId, payload: &[u8]) {
        let id = if self.file.is_29bit() {
            isotp::OBD_FUNCTIONAL_29
        } else {
            isotp::OBD_FUNCTIONAL_11
        };
        self.sim
            .act::<Tester>(tester, |t, cx| t.functional(cx, id, payload));
    }

    pub fn physical(&mut self, tester: NodeId, module: &str, payload: &[u8]) {
        let Some(m) = self.file.module(module) else {
            return;
        };
        let (tx, rx) = (m.request(), m.response());
        self.sim
            .act::<Tester>(tester, |t, cx| t.request(cx, tx, rx, payload));
    }

    pub fn run_for(&mut self, d: Nanos) {
        self.sim.run_for(d);
    }
}
