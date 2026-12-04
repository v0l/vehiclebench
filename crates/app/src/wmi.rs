#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wmi {
    pub maker: &'static str,
    pub country: &'static str,
}

const TABLE: &str = include_str!("../../../data/samples/nhtsa_vpic_wmi.csv");

pub fn lookup(vin: &str) -> Option<Wmi> {
    let wmi = vin.get(..3)?;
    TABLE.lines().skip(1).find_map(|line| {
        let mut f = line.split(',');
        let code = f.next()?;
        let maker = f.next()?;
        let country = f.next()?;
        code.eq_ignore_ascii_case(wmi)
            .then_some(Wmi { maker, country })
    })
}

pub fn table_size() -> usize {
    TABLE.lines().skip(1).filter(|l| !l.is_empty()).count()
}
