use crate::Error;
use crate::model::{
    Axis, AxisRef, AxisValues, DataType, Definition, Endian, Ident, Layout, Order, Parameter,
    Scaling, Switch,
};
use crate::xml::{self, Import, Skipped, float, hex, hex_bytes};

const FORMAT: &str = "RomRaider or ECUFlash XML";

#[derive(Debug, Clone, Default)]
struct Attrs(Vec<(String, String)>);

impl Attrs {
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    fn merge(&mut self, other: &Attrs) {
        for (k, v) in &other.0 {
            match self
                .0
                .iter_mut()
                .find(|(key, _)| key.eq_ignore_ascii_case(k))
            {
                Some(slot) => slot.1 = v.clone(),
                None => self.0.push((k.clone(), v.clone())),
            }
        }
    }

    fn of(node: roxmltree::Node<'_, '_>) -> Attrs {
        Attrs(
            node.attributes()
                .map(|a| (a.name().to_string(), a.value().to_string()))
                .collect(),
        )
    }
}

#[derive(Debug, Clone, Default)]
struct Spec {
    attrs: Attrs,
    scaling: Option<Attrs>,
    description: Option<String>,
    data: Vec<String>,
    blob: Vec<(String, String)>,
    states: Vec<(String, String)>,
    axes: Vec<Spec>,
}

impl Spec {
    fn of(node: roxmltree::Node<'_, '_>) -> Spec {
        let mut spec = Spec {
            attrs: Attrs::of(node),
            ..Spec::default()
        };
        for c in node.children().filter(|c| c.is_element()) {
            match c.tag_name().name().to_ascii_lowercase().as_str() {
                "table" => spec.axes.push(Spec::of(c)),
                "scaling" => spec.scaling = Some(Attrs::of(c)),
                "description" => spec.description = Some(c.text().unwrap_or("").trim().to_string()),
                "data" => match (c.attribute("name"), c.attribute("value")) {
                    (Some(name), Some(value)) => {
                        spec.blob.push((name.to_string(), value.to_string()))
                    }
                    _ => spec.data.push(c.text().unwrap_or("").trim().to_string()),
                },
                "state" => spec.states.push((
                    c.attribute("name").unwrap_or("").to_string(),
                    c.attribute("data").unwrap_or("").to_string(),
                )),
                _ => {}
            }
        }
        spec
    }

    fn name(&self) -> &str {
        self.attrs.get("name").unwrap_or("")
    }

    fn kind(&self) -> String {
        self.attrs.get("type").unwrap_or("").to_ascii_lowercase()
    }

    fn merge(&mut self, child: &Spec) {
        self.attrs.merge(&child.attrs);
        if let Some(s) = &child.scaling {
            match &mut self.scaling {
                Some(mine) => mine.merge(s),
                None => self.scaling = Some(s.clone()),
            }
        }
        if child.description.is_some() {
            self.description.clone_from(&child.description);
        }
        if !child.data.is_empty() {
            self.data.clone_from(&child.data);
        }
        if !child.blob.is_empty() {
            self.blob.clone_from(&child.blob);
        }
        for (name, data) in &child.states {
            match self
                .states
                .iter_mut()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                Some(slot) => slot.1.clone_from(data),
                None => self.states.push((name.clone(), data.clone())),
            }
        }
        for (i, axis) in child.axes.iter().enumerate() {
            match self.matching_axis(axis, i) {
                Some(slot) => {
                    let name = self.axes[slot].attrs.get("name").map(str::to_string);
                    self.axes[slot].merge(axis);
                    if let Some(name) = name {
                        self.axes[slot]
                            .attrs
                            .merge(&Attrs(vec![("name".into(), name)]));
                    }
                }
                None => self.axes.push(axis.clone()),
            }
        }
    }

    fn matching_axis(&self, axis: &Spec, position: usize) -> Option<usize> {
        let kind = axis.kind();
        if !kind.is_empty() {
            return self.axes.iter().position(|a| a.kind() == kind);
        }
        if let Some(i) = self.axes.iter().position(|a| a.name() == axis.name()) {
            return Some(i);
        }
        let by_letter = match axis.name().to_ascii_lowercase().as_str() {
            "x" => Some("x axis"),
            "y" => Some("y axis"),
            _ => None,
        };
        if let Some(letter) = by_letter
            && let Some(i) = self.axes.iter().position(|a| a.kind().ends_with(letter))
        {
            return Some(i);
        }
        (position < self.axes.len()).then_some(position)
    }
}

#[derive(Debug, Clone, Default)]
struct Rom {
    id: String,
    bases: Vec<String>,
    ident: Option<Ident>,
    ram_offset: u64,
    scalings: Vec<Spec>,
    tables: Vec<Spec>,
    title: String,
}

fn rom_of(node: roxmltree::Node<'_, '_>) -> Result<Rom, Error> {
    if node
        .children()
        .any(|c| c.is_element() && matches!(c.tag_name().name(), "scales" | "tables"))
    {
        return Ok(dtd_rom(node));
    }
    let mut rom = Rom::default();
    if let Some(base) = node.attribute("base") {
        rom.bases.push(base.to_string());
    }
    for c in node.children().filter(|c| c.is_element()) {
        match c.tag_name().name().to_ascii_lowercase().as_str() {
            "romid" => {
                let field = |name: &str| xml::text(c, name);
                rom.id = field("xmlid").unwrap_or_default();
                let address = field("internalidaddress").as_deref().and_then(hex);
                let text = field("internalidstring");
                if let (Some(address), Some(text)) = (address, text)
                    && !text.is_empty()
                {
                    rom.ident = Some(Ident { address, text });
                }
                rom.ram_offset = field("ramoffset").as_deref().and_then(hex).unwrap_or(0);
                rom.title = ["make", "model", "submodel", "market", "year"]
                    .iter()
                    .filter_map(|f| field(f))
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            "include" => rom.bases.push(c.text().unwrap_or("").trim().to_string()),
            "scaling" => rom.scalings.push(Spec::of(c)),
            "table" => rom.tables.push(Spec::of(c)),
            _ => {}
        }
    }
    Ok(rom)
}

fn attrs(pairs: &[(&str, Option<&str>)]) -> Attrs {
    Attrs(
        pairs
            .iter()
            .filter_map(|(k, v)| v.map(|v| (k.to_string(), v.to_string())))
            .collect(),
    )
}

fn elements<'a, 'i>(n: roxmltree::Node<'a, 'i>) -> Vec<roxmltree::Node<'a, 'i>> {
    n.children().filter(|c| c.is_element()).collect()
}

fn dtd_rom(node: roxmltree::Node<'_, '_>) -> Rom {
    let mut rom = Rom {
        id: node.attribute("name").unwrap_or("").to_string(),
        title: node.attribute("description").unwrap_or("").to_string(),
        ..Rom::default()
    };
    if let Some(base) = node.attribute("base") {
        rom.bases.push(base.to_string());
    }
    if let (Some(address), Some(text)) = (
        node.attribute("idaddress").and_then(hex),
        node.attribute("idstring"),
    ) {
        rom.ident = Some(Ident {
            address,
            text: text.to_string(),
        });
    }
    for section in elements(node) {
        match section.tag_name().name() {
            "scales" => {
                for scale in elements(section)
                    .into_iter()
                    .filter(|s| s.has_tag_name("scale"))
                {
                    let unit = scale.children().find(|u| u.has_tag_name("unit"));
                    let unit_attr = |k: &str| unit.and_then(|u| u.attribute(k));
                    rom.scalings.push(Spec {
                        attrs: attrs(&[
                            ("name", scale.attribute("name")),
                            ("storagetype", scale.attribute("storagetype")),
                            ("endian", scale.attribute("endian")),
                            ("units", unit_attr("name")),
                            ("expression", unit_attr("to_real")),
                            ("to_byte", unit_attr("to_byte")),
                        ]),
                        ..Spec::default()
                    });
                }
            }
            "tables" => {
                for category in elements(section) {
                    let cat = category.attribute("name");
                    for t in elements(category) {
                        if let Some(spec) = dtd_table(t, cat) {
                            rom.tables.push(spec);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    rom
}

fn dtd_table(t: roxmltree::Node<'_, '_>, category: Option<&str>) -> Option<Spec> {
    let tag = t.tag_name().name();
    let kind = match tag {
        "table3d" => "3D",
        "table2d" => "2D",
        "parameter" => "1D",
        "switch" => "Switch",
        _ => return None,
    };
    let a = |k: &str| t.attribute(k);
    let size = if tag == "table2d" { a("size") } else { None };
    let mut spec = Spec {
        attrs: attrs(&[
            ("name", a("name")),
            ("type", Some(kind)),
            ("category", category),
            ("scaling", a("scale")),
            ("address", a("address")),
            ("sizex", a("sizex")),
            ("sizey", a("sizey").or(size)),
        ]),
        ..Spec::default()
    };
    for c in t.children().filter(|c| c.is_element()) {
        let ca = |k: &str| c.attribute(k);
        match c.tag_name().name() {
            "description" => spec.description = Some(c.text().unwrap_or("").trim().to_string()),
            "on" | "off" => spec.states.push((
                c.tag_name().name().to_string(),
                ca("data").unwrap_or("").to_string(),
            )),
            name @ ("axis" | "xaxis" | "yaxis") => {
                let is_static = ca("static").is_some_and(|v| v.eq_ignore_ascii_case("true"));
                let letter = if name == "xaxis" { "X" } else { "Y" };
                let kind = if is_static {
                    format!("Static {letter} Axis")
                } else {
                    format!("{letter} Axis")
                };
                let address = if tag == "table2d" {
                    a("axisaddress").or(ca("address"))
                } else if name == "xaxis" {
                    a("xaddress").or(ca("address"))
                } else {
                    a("yaddress").or(ca("address"))
                };
                let data = c
                    .children()
                    .find(|d| d.has_tag_name("data"))
                    .and_then(|d| d.text())
                    .map(|d| d.split_whitespace().map(str::to_string).collect())
                    .unwrap_or_default();
                spec.axes.push(Spec {
                    attrs: attrs(&[
                        ("name", ca("name")),
                        ("type", Some(&kind)),
                        ("scaling", ca("scale")),
                        ("address", address),
                        ("elements", ca("size")),
                    ]),
                    data,
                    ..Spec::default()
                });
            }
            _ => {}
        }
    }
    Some(spec)
}

pub fn import(files: &[&[u8]], rom: Option<&str>) -> Result<Import, Error> {
    let mut roms = Vec::new();
    for bytes in files {
        let source = xml::decode(bytes);
        let doc = xml::parse(&source)?;
        let root = doc.root_element();
        match root.tag_name().name() {
            "rom" => roms.push(rom_of(root)?),
            "roms" => {
                for r in root.children().filter(|c| c.has_tag_name("rom")) {
                    roms.push(rom_of(r)?);
                }
            }
            other => {
                return Err(Error::Unsupported {
                    format: FORMAT,
                    what: format!("root element {other:?}, expected rom or roms"),
                });
            }
        }
    }
    let target = pick(&roms, rom)?;
    let chain = chain(&roms, target)?;
    build(&chain)
}

fn pick<'a>(roms: &'a [Rom], wanted: Option<&str>) -> Result<&'a Rom, Error> {
    if let Some(id) = wanted {
        return roms
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| Error::Invalid(format!("no rom with xmlid {id:?}")));
    }
    let leaves: Vec<&Rom> = roms
        .iter()
        .filter(|r| !roms.iter().any(|o| o.bases.contains(&r.id)))
        .collect();
    match leaves.as_slice() {
        [one] => Ok(one),
        [] => Err(Error::Invalid("no rom definition found".into())),
        many => Err(Error::Invalid(format!(
            "several roms, pick one of {}",
            many.iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

fn chain<'a>(roms: &'a [Rom], target: &'a Rom) -> Result<Vec<&'a Rom>, Error> {
    let mut out: Vec<&Rom> = Vec::new();
    let mut visiting: Vec<&str> = Vec::new();
    fn visit<'a>(
        roms: &'a [Rom],
        rom: &'a Rom,
        out: &mut Vec<&'a Rom>,
        visiting: &mut Vec<&'a str>,
    ) -> Result<(), Error> {
        if out.iter().any(|r| std::ptr::eq(*r, rom)) {
            return Ok(());
        }
        if visiting.contains(&rom.id.as_str()) {
            return Err(Error::Invalid(format!("rom {:?} includes itself", rom.id)));
        }
        visiting.push(&rom.id);
        for base in &rom.bases {
            let b = roms.iter().find(|r| &r.id == base).ok_or_else(|| {
                Error::Invalid(format!(
                    "rom {:?} needs base {base:?}, import that file too",
                    rom.id
                ))
            })?;
            visit(roms, b, out, visiting)?;
        }
        visiting.pop();
        out.push(rom);
        Ok(())
    }
    visit(roms, target, &mut out, &mut visiting)?;
    Ok(out)
}

fn build(chain: &[&Rom]) -> Result<Import, Error> {
    let mut tables: Vec<Spec> = Vec::new();
    let mut scalings: Vec<Spec> = Vec::new();
    let mut ident = None;
    let mut ram_offset = 0;
    let mut title = String::new();
    for rom in chain {
        for s in &rom.scalings {
            match scalings.iter_mut().find(|t| t.name() == s.name()) {
                Some(t) => t.merge(s),
                None => scalings.push(s.clone()),
            }
        }
        for s in &rom.tables {
            match tables.iter_mut().find(|t| t.name() == s.name()) {
                Some(t) => t.merge(s),
                None => tables.push(s.clone()),
            }
        }
        if rom.ident.is_some() {
            ident.clone_from(&rom.ident);
        }
        if rom.ram_offset != 0 {
            ram_offset = rom.ram_offset;
        }
        if !rom.title.is_empty() {
            title.clone_from(&rom.title);
        }
    }
    let target = chain.last().map(|r| r.id.clone()).unwrap_or_default();
    let mut def = Definition {
        title: if title.is_empty() {
            target.clone()
        } else {
            format!("{target} {title}")
        },
        ident,
        ..Definition::default()
    };
    let ctx = Ctx {
        scalings: &scalings,
        ram_offset,
    };
    let mut names = Vec::new();
    let mut skipped = Vec::new();
    for t in &tables {
        let name = t.name().to_string();
        if t.attrs
            .get("storageaddress")
            .or(t.attrs.get("address"))
            .is_none()
        {
            continue;
        }
        let result = if t.kind() == "switch" || ctx.storage(t).as_deref() == Some("bloblist") {
            ctx.switch(t).map(Item::Switch)
        } else {
            ctx.parameter(t).map(Item::Parameter)
        };
        match result {
            Ok(Item::Parameter(mut p)) => {
                p.name = xml::unique(&mut names, &name);
                def.parameters.push(p);
            }
            Ok(Item::Switch(mut s)) => {
                s.name = xml::unique(&mut names, &name);
                def.switches.push(s);
            }
            Err(reason) => skipped.push(Skipped { name, reason }),
        }
    }
    def.validate()?;
    Ok(Import {
        definition: def,
        skipped,
    })
}

enum Item {
    Parameter(Parameter),
    Switch(Switch),
}

struct Ctx<'a> {
    scalings: &'a [Spec],
    ram_offset: u64,
}

struct Scale {
    scaling: Scaling,
    units: String,
    min: Option<f64>,
    max: Option<f64>,
}

impl Ctx<'_> {
    fn named_scaling(&self, spec: &Spec) -> Option<&Spec> {
        let name = spec.attrs.get("scaling")?;
        self.scalings.iter().find(|s| s.name() == name)
    }

    fn attr(&self, spec: &Spec, key: &str) -> Option<String> {
        if let Some(v) = spec.attrs.get(key) {
            return Some(v.to_string());
        }
        if let Some(v) = spec.scaling.as_ref().and_then(|s| s.get(key)) {
            return Some(v.to_string());
        }
        self.named_scaling(spec)
            .and_then(|s| s.attrs.get(key))
            .map(str::to_string)
    }

    fn storage(&self, spec: &Spec) -> Option<String> {
        self.attr(spec, "storagetype")
            .map(|s| s.to_ascii_lowercase())
    }

    fn address(&self, spec: &Spec) -> Result<u64, String> {
        let raw = spec
            .attrs
            .get("storageaddress")
            .or_else(|| spec.attrs.get("address"))
            .ok_or("no address")?;
        let address = hex(raw).ok_or(format!("bad address {raw:?}"))?;
        let before_ram = spec
            .attrs
            .get("beforeram")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        if before_ram || self.ram_offset == 0 {
            return Ok(address);
        }
        address
            .checked_sub(self.ram_offset)
            .ok_or(format!("address {address:#x} lies below the ram offset"))
    }

    fn layout(&self, spec: &Spec) -> Result<Layout, String> {
        let storage = self.storage(spec).unwrap_or_else(|| "uint8".into());
        let data_type = match storage.as_str() {
            "uint8" => DataType::U8,
            "uint16" => DataType::U16,
            "uint32" => DataType::U32,
            "int8" => DataType::I8,
            "int16" => DataType::I16,
            "int32" => DataType::I32,
            "float" => DataType::F32,
            other => return Err(format!("storage type {other:?} is not modelled")),
        };
        let endian = match self.attr(spec, "endian").map(|e| e.to_ascii_lowercase()) {
            None => Endian::Big,
            Some(e) if e == "big" => Endian::Big,
            Some(e) if e == "little" => Endian::Little,
            Some(e) => return Err(format!("endian {e:?} is not big or little")),
        };
        for flip in ["flipx", "flipy"] {
            if spec
                .attrs
                .get(flip)
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            {
                return Err(format!("{flip} is not modelled"));
            }
        }
        let swap = spec
            .attrs
            .get("swapxy")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        Ok(Layout {
            address: self.address(spec)?,
            data_type,
            endian,
            stride: None,
            order: if swap { Order::Column } else { Order::Row },
            mask: None,
        })
    }

    fn scale(&self, spec: &Spec) -> Result<Scale, String> {
        let pick = |a: &str, b: &str| self.attr(spec, a).or_else(|| self.attr(spec, b));
        let to_real = pick("expression", "toexpr").unwrap_or_else(|| "x".into());
        let to_raw = pick("to_byte", "frexpr");
        let scaling = Scaling::formula(&to_real, to_raw.as_deref());
        scaling.compile().map_err(|e| e.to_string())?;
        let units = match &spec.scaling {
            Some(s) => s.get("units").map(str::to_string),
            None => self
                .named_scaling(spec)
                .and_then(|s| s.attrs.get("units"))
                .map(str::to_string),
        };
        let limit = |key: &str| {
            spec.scaling
                .as_ref()
                .and_then(|s| s.get(key))
                .or_else(|| self.named_scaling(spec).and_then(|s| s.attrs.get(key)))
                .and_then(float)
        };
        Ok(Scale {
            scaling,
            units: units.unwrap_or_default(),
            min: limit("min"),
            max: limit("max"),
        })
    }

    fn count(spec: &Spec, keys: &[&str]) -> Option<usize> {
        keys.iter()
            .find_map(|k| spec.attrs.get(k))
            .and_then(|v| v.trim().parse::<usize>().ok())
    }

    fn axis(&self, spec: &Spec, fallback: Option<usize>) -> Result<Axis, String> {
        let kind = spec.kind();
        let name = if spec.name().is_empty() {
            kind.clone()
        } else {
            spec.name().to_string()
        };
        let count = Ctx::count(spec, &["elements", "sizey", "sizex", "size"])
            .or(fallback)
            .ok_or(format!("axis {name:?} has no size"))?;
        if kind.starts_with("static") {
            let data: Vec<String> = spec.data.iter().take(count).cloned().collect();
            if data.len() != count {
                return Err(format!(
                    "static axis {name:?} has {} values, expected {count}",
                    data.len()
                ));
            }
            let numbers: Option<Vec<f64>> = data.iter().map(|d| float(d)).collect();
            let values = match numbers {
                Some(values) => AxisValues::Fixed { values },
                None => AxisValues::Labels { labels: data },
            };
            let units = spec.scaling.as_ref().and_then(|s| s.get("units"));
            return Ok(Axis {
                name,
                units: units.unwrap_or_default().to_string(),
                values,
                scaling: Scaling::default(),
                min: None,
                max: None,
            });
        }
        let scale = self.scale(spec)?;
        Ok(Axis {
            name,
            units: scale.units,
            values: AxisValues::Stored {
                layout: self.layout(spec)?,
                count,
            },
            scaling: scale.scaling,
            min: scale.min,
            max: scale.max,
        })
    }

    fn parameter(&self, spec: &Spec) -> Result<Parameter, String> {
        let kind = spec.kind();
        let layout = self.layout(spec)?;
        let scale = self.scale(spec)?;
        let find = |letter: &str| {
            spec.axes.iter().find(|a| {
                let k = a.kind();
                k == format!("{letter} axis") || k == format!("static {letter} axis")
            })
        };
        let axes = match kind.as_str() {
            "1d" | "" if spec.axes.is_empty() => {
                if Ctx::count(spec, &["elements", "sizey", "sizex"]).unwrap_or(1) > 1 {
                    return Err("a 1D table with more than one element is not modelled".into());
                }
                Vec::new()
            }
            "2d" | "" => {
                let a = find("y")
                    .or_else(|| find("x"))
                    .or(spec.axes.first())
                    .ok_or("2D table without an axis")?;
                let size = Ctx::count(spec, &["sizey", "sizex", "elements"]);
                vec![self.axis(a, size)?]
            }
            "3d" => {
                let x = find("x").ok_or("3D table without an X axis")?;
                let y = find("y").ok_or("3D table without a Y axis")?;
                vec![
                    self.axis(x, Ctx::count(spec, &["sizex"]))?,
                    self.axis(y, Ctx::count(spec, &["sizey"]))?,
                ]
            }
            other => return Err(format!("table type {other:?} is not modelled")),
        };
        Ok(Parameter {
            name: String::new(),
            description: spec.description.clone().unwrap_or_default(),
            categories: self
                .attr(spec, "category")
                .filter(|c| !c.is_empty())
                .into_iter()
                .collect(),
            units: scale.units,
            layout,
            scaling: scale.scaling,
            min: scale.min,
            max: scale.max,
            soft_min: None,
            soft_max: None,
            limits: None,
            axes: axes.into_iter().map(AxisRef::Own).collect(),
        })
    }

    fn switch(&self, spec: &Spec) -> Result<Switch, String> {
        let address = self.address(spec)?;
        let mut states = spec.states.clone();
        if states.is_empty()
            && let Some(s) = self.named_scaling(spec)
        {
            states = s.blob.clone();
        }
        let find = |names: &[&str]| {
            states
                .iter()
                .find(|(n, _)| names.iter().any(|w| n.eq_ignore_ascii_case(w)))
                .map(|(_, d)| d.clone())
        };
        let on = find(&["on", "enabled", "enable"]).ok_or("no on state")?;
        let off = find(&["off", "disabled", "disable"]).ok_or("no off state")?;
        if states.len() != 2 {
            return Err(format!(
                "{} states, only on and off are modelled",
                states.len()
            ));
        }
        let on = hex_bytes(&on).ok_or(format!("bad state data {on:?}"))?;
        let off = hex_bytes(&off).ok_or(format!("bad state data {off:?}"))?;
        if on.len() != off.len() {
            return Err("on and off data differ in length".into());
        }
        Ok(Switch {
            name: String::new(),
            description: spec.description.clone().unwrap_or_default(),
            categories: self
                .attr(spec, "category")
                .filter(|c| !c.is_empty())
                .into_iter()
                .collect(),
            address,
            on,
            off,
            limits: None,
        })
    }
}
