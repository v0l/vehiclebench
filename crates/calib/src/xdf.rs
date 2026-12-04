use roxmltree::Node;

use crate::Error;
use crate::model::{
    Axis, AxisRef, AxisValues, DataType, Definition, Endian, Layout, Order, Parameter, Scaling,
};
use crate::xml::{self, Import, Skipped, child, children, float, int, text};

const FORMAT: &str = "XDF";
const SIGNED: u64 = 0x01;
const LSB_FIRST: u64 = 0x02;
const COLUMN_MAJOR: u64 = 0x04;
const FLOAT: u64 = 0x1_0000;

struct Defaults {
    bits: u32,
    signed: bool,
    lsb_first: bool,
    float: bool,
    offset: i64,
}

struct Context {
    defaults: Defaults,
    categories: Vec<(u64, String)>,
    names: Vec<String>,
}

struct Embedded {
    address: u64,
    data_type: DataType,
    endian: Endian,
    order: Order,
    rows: usize,
    cols: usize,
    stride: Option<u32>,
}

pub fn import(bytes: &[u8]) -> Result<Import, Error> {
    let source = xml::decode(bytes);
    let doc = xml::parse(&source)?;
    let root = doc.root_element();
    if !root.tag_name().name().eq_ignore_ascii_case("XDFFORMAT") {
        return Err(Error::Unsupported {
            format: FORMAT,
            what: format!(
                "root element {:?}, only XML XDF with XDFFORMAT is read",
                root.tag_name().name()
            ),
        });
    }
    let header = child(root, "XDFHEADER");
    let mut ctx = Context {
        defaults: defaults(header),
        categories: Vec::new(),
        names: Vec::new(),
    };
    let mut def = Definition::default();
    if let Some(h) = header {
        def.title = text(h, "deftitle").unwrap_or_default();
        def.description = text(h, "description").unwrap_or_default();
        for c in children(h, "CATEGORY") {
            if let (Some(index), Some(name)) =
                (c.attribute("index").and_then(int), c.attribute("name"))
            {
                ctx.categories.push((index, name.to_string()));
            }
        }
    }
    let mut skipped = Vec::new();
    for node in root.children().filter(|n| n.is_element()) {
        let tag = node.tag_name().name().to_ascii_uppercase();
        let title = text(node, "title").unwrap_or_default();
        let result = match tag.as_str() {
            "XDFHEADER" => continue,
            "XDFCONSTANT" => constant(&ctx, node).map(Some),
            "XDFTABLE" => table(&ctx, node).map(Some),
            "XDFFUNCTION" => function(&ctx, node).map(Some),
            "XDFFLAG" => flag(&ctx, node).map(Some),
            other => Err(format!("{other} is not modelled")),
        };
        match result {
            Ok(Some(mut p)) => {
                p.name = xml::unique(&mut ctx.names, &title);
                def.parameters.push(p);
            }
            Ok(None) => {}
            Err(reason) => skipped.push(Skipped {
                name: if title.is_empty() { tag } else { title },
                reason,
            }),
        }
    }
    def.validate()?;
    Ok(Import {
        definition: def,
        skipped,
    })
}

fn defaults(header: Option<Node<'_, '_>>) -> Defaults {
    let mut d = Defaults {
        bits: 8,
        signed: false,
        lsb_first: false,
        float: false,
        offset: 0,
    };
    let Some(h) = header else { return d };
    if let Some(n) = child(h, "DEFAULTS") {
        let flag = |name: &str| n.attribute(name).and_then(int).map(|v| v != 0);
        if let Some(bits) = n.attribute("datasizeinbits").and_then(int) {
            d.bits = bits as u32;
        }
        d.signed = flag("signed").unwrap_or(false);
        d.lsb_first = flag("lsbfirst").unwrap_or(false);
        d.float = flag("float").unwrap_or(false);
    }
    if let Some(b) = child(h, "BASEOFFSET") {
        let offset = b.attribute("offset").and_then(int).unwrap_or(0) as i64;
        let subtract = b.attribute("subtract").and_then(int).unwrap_or(0) != 0;
        d.offset = if subtract { -offset } else { offset };
    }
    d
}

fn embedded(ctx: &Context, node: Node<'_, '_>) -> Result<Option<Embedded>, String> {
    let Some(e) = child(node, "EMBEDDEDDATA") else {
        return Ok(None);
    };
    let Some(address) = e.attribute("mmedaddress").and_then(int) else {
        return Ok(None);
    };
    let d = &ctx.defaults;
    let bits = e
        .attribute("mmedelementsizebits")
        .and_then(int)
        .map(|b| b as u32)
        .unwrap_or(d.bits);
    let (signed, lsb_first, is_float, column) = match e.attribute("mmedtypeflags").and_then(int) {
        Some(flags) => {
            let known = SIGNED | LSB_FIRST | COLUMN_MAJOR | FLOAT;
            if flags & !known != 0 {
                return Err(format!("mmedtypeflags {flags:#x} has bits we do not know"));
            }
            (
                flags & SIGNED != 0,
                flags & LSB_FIRST != 0,
                flags & FLOAT != 0,
                flags & COLUMN_MAJOR != 0,
            )
        }
        None => (d.signed, d.lsb_first, d.float, false),
    };
    let data_type = DataType::from_bits(bits, signed, is_float).ok_or_else(|| {
        format!("no data type for {bits} bits, signed {signed}, float {is_float}")
    })?;
    let address = (address as i64)
        .checked_add(d.offset)
        .filter(|a| *a >= 0)
        .ok_or_else(|| {
            format!(
                "address {address:#x} with base offset {} is negative",
                d.offset
            )
        })? as u64;
    let count = |name: &str| e.attribute(name).and_then(int).unwrap_or(1).max(1) as usize;
    let (rows, cols) = (count("mmedrowcount"), count("mmedcolcount"));
    let size_bits = u64::from(bits);
    let major = e
        .attribute("mmedmajorstridebits")
        .and_then(int)
        .unwrap_or(0);
    let minor = e
        .attribute("mmedminorstridebits")
        .and_then(int)
        .unwrap_or(0);
    let packed = |s: u64| s == 0 || s == size_bits;
    let stride = if packed(major) && packed(minor) {
        None
    } else if (rows == 1 || cols == 1) && minor == 0 && major % 8 == 0 && major > size_bits {
        Some((major / 8) as u32)
    } else {
        return Err(format!(
            "strides {major} and {minor} bits on a {rows} by {cols} table are not modelled"
        ));
    };
    Ok(Some(Embedded {
        address,
        data_type,
        endian: if lsb_first {
            Endian::Little
        } else {
            Endian::Big
        },
        order: if column { Order::Column } else { Order::Row },
        rows,
        cols,
        stride,
    }))
}

fn layout(e: &Embedded) -> Layout {
    Layout {
        address: e.address,
        data_type: e.data_type,
        endian: e.endian,
        stride: e.stride,
        order: e.order,
        mask: None,
    }
}

fn scaling(node: Node<'_, '_>) -> Result<Scaling, String> {
    let Some(math) = child(node, "MATH") else {
        return Ok(Scaling::default());
    };
    let equation = math.attribute("equation").unwrap_or("x");
    for var in children(math, "VAR") {
        let id = var.attribute("id").unwrap_or("");
        if !id.eq_ignore_ascii_case("x") {
            return Err(format!(
                "equation {equation:?} uses variable {id:?}, only x is read"
            ));
        }
    }
    let s = Scaling::formula(equation, None);
    s.compile().map_err(|e| e.to_string())?;
    Ok(s)
}

fn categories(ctx: &Context, node: Node<'_, '_>) -> Vec<String> {
    children(node, "CATEGORYMEM")
        .filter_map(|m| m.attribute("category").and_then(int))
        .filter_map(|c| {
            ctx.categories
                .iter()
                .find(|(i, _)| *i + 1 == c)
                .map(|(_, n)| n.clone())
        })
        .collect()
}

fn opt_float(node: Node<'_, '_>, name: &str) -> Option<f64> {
    text(node, name).as_deref().and_then(float)
}

fn base(ctx: &Context, node: Node<'_, '_>, layout: Layout) -> Parameter {
    Parameter {
        name: String::new(),
        description: text(node, "description").unwrap_or_default(),
        categories: categories(ctx, node),
        units: String::new(),
        layout,
        scaling: Scaling::default(),
        min: None,
        max: None,
        soft_min: None,
        soft_max: None,
        limits: None,
        axes: Vec::new(),
    }
}

fn constant(ctx: &Context, node: Node<'_, '_>) -> Result<Parameter, String> {
    let e = embedded(ctx, node)?.ok_or("no data address")?;
    let mut p = base(ctx, node, layout(&e));
    p.units = text(node, "units").unwrap_or_default();
    p.scaling = scaling(node)?;
    p.min = opt_float(node, "rangelow");
    p.max = opt_float(node, "rangehigh");
    Ok(p)
}

fn flag(ctx: &Context, node: Node<'_, '_>) -> Result<Parameter, String> {
    let e = embedded(ctx, node)?.ok_or("no data address")?;
    let mask = text(node, "mask")
        .as_deref()
        .and_then(xml::hex)
        .filter(|m| *m != 0 && *m <= u64::from(u32::MAX))
        .ok_or("no usable mask")? as u32;
    let mut l = layout(&e);
    l.data_type = match l.data_type {
        DataType::I8 => DataType::U8,
        DataType::I16 => DataType::U16,
        DataType::I32 | DataType::F32 => DataType::U32,
        other => other,
    };
    l.mask = Some(mask);
    let mut p = base(ctx, node, l);
    p.min = Some(0.0);
    p.max = Some(f64::from(mask >> mask.trailing_zeros()));
    Ok(p)
}

fn axis_node<'a, 'i>(node: Node<'a, 'i>, id: &str) -> Option<Node<'a, 'i>> {
    children(node, "XDFAXIS").find(|a| {
        a.attribute("id")
            .is_some_and(|v| v.eq_ignore_ascii_case(id))
    })
}

fn axis(ctx: &Context, node: Node<'_, '_>, name: &str, points: usize) -> Result<Axis, String> {
    let units = text(node, "units").unwrap_or_default();
    let indexcount = text(node, "indexcount")
        .as_deref()
        .and_then(int)
        .map(|n| n as usize);
    if let Some(n) = indexcount
        && n != points
    {
        return Err(format!(
            "axis {name} has indexcount {n} but the table has {points} points"
        ));
    }
    let values = match embedded(ctx, node)? {
        Some(e) => {
            if e.rows * e.cols < points {
                return Err(format!("axis {name} stores fewer than {points} points"));
            }
            let mut l = layout(&e);
            l.order = Order::Row;
            AxisValues::Stored {
                layout: l,
                count: points,
            }
        }
        None => labels(node, points),
    };
    let fixed = !matches!(values, AxisValues::Stored { .. });
    Ok(Axis {
        name: name.to_string(),
        units,
        values,
        scaling: if fixed {
            Scaling::default()
        } else {
            scaling(node)?
        },
        min: opt_float(node, "min"),
        max: opt_float(node, "max"),
    })
}

fn labels(node: Node<'_, '_>, points: usize) -> AxisValues {
    let mut labels = vec![String::new(); points];
    for l in children(node, "LABEL") {
        if let Some(i) = l.attribute("index").and_then(int).map(|i| i as usize)
            && i < points
        {
            labels[i] = l.attribute("value").unwrap_or("").to_string();
        }
    }
    let numbers: Option<Vec<f64>> = labels.iter().map(|l| float(l)).collect();
    match numbers {
        Some(values) => AxisValues::Fixed { values },
        None if labels.iter().all(String::is_empty) => AxisValues::Fixed {
            values: (0..points).map(|i| i as f64).collect(),
        },
        None => AxisValues::Labels { labels },
    }
}

fn table(ctx: &Context, node: Node<'_, '_>) -> Result<Parameter, String> {
    let z = axis_node(node, "z").ok_or("no z axis")?;
    let e = embedded(ctx, z)?.ok_or("no data address")?;
    let mut p = base(ctx, node, layout(&e));
    p.units = text(z, "units").unwrap_or_default();
    p.scaling = scaling(z)?;
    p.min = opt_float(z, "min");
    p.max = opt_float(z, "max");
    for (id, points) in [("x", e.cols), ("y", e.rows)] {
        if points > 1 {
            let n = axis_node(node, id).ok_or(format!("no {id} axis"))?;
            p.axes.push(AxisRef::Own(axis(ctx, n, id, points)?));
        }
    }
    if e.cols == 1 && e.rows > 1 {
        p.layout.order = Order::Row;
    }
    Ok(p)
}

fn function(ctx: &Context, node: Node<'_, '_>) -> Result<Parameter, String> {
    let x = axis_node(node, "x").ok_or("no x axis")?;
    let y = axis_node(node, "y").ok_or("no y axis")?;
    let e = embedded(ctx, y)?.ok_or("no data address")?;
    let points = text(y, "indexcount")
        .as_deref()
        .and_then(int)
        .map(|n| n as usize)
        .unwrap_or(e.rows * e.cols);
    let mut l = layout(&e);
    l.order = Order::Row;
    let mut p = base(ctx, node, l);
    p.units = text(y, "units").unwrap_or_default();
    p.scaling = scaling(y)?;
    p.min = opt_float(y, "min");
    p.max = opt_float(y, "max");
    p.axes.push(AxisRef::Own(axis(ctx, x, "x", points)?));
    Ok(p)
}
