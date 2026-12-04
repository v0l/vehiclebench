mod common;

use calib::{DataType, Endian, Error, Expr, Scaling, read_values, write};
use common::{definition, scalar};

#[test]
fn formulas_follow_precedence_and_brackets() {
    let cases = [
        ("x", 7.0, 7.0),
        ("X/10", 25.0, 2.5),
        ("x*100/255", 51.0, 20.0),
        ("(x/4)-48", 200.0, 2.0),
        ("x*(-40)", 2.0, -80.0),
        ("100-((x/45)*100)", 9.0, 80.0),
        ("-x+1", 3.0, -2.0),
        ("2^x", 3.0, 8.0),
        ("x*.15469416-14.6959452", 0.0, -14.6959452),
        ("1e3*x", 2.0, 2000.0),
        ("1000/((1023/x) - 1)", 341.0, 500.0),
    ];
    for (text, x, want) in cases {
        let got = Expr::parse(text).unwrap().eval(x);
        assert!((got - want).abs() < 1e-9, "{text} at {x}: {got} != {want}");
    }
}

#[test]
fn formulas_with_one_x_invert() {
    let cases = [
        "x/10",
        "(x/4)-48",
        "x*(-40)",
        "100-((x/45)*100)",
        "250-(x/10)",
        "1000/(x*.00321)",
        "(x/268)*.7375621492772654",
        "-x+1",
        "2^x",
        "x^2",
    ];
    for text in cases {
        let e = Expr::parse(text).unwrap();
        assert!(e.invertible(), "{text}");
        for raw in [3.0, 17.0, 200.0] {
            let back = e.invert(e.eval(raw)).unwrap();
            assert!((back - raw).abs() < 1e-9, "{text} at {raw}: {back}");
        }
    }
}

#[test]
fn a_formula_with_two_x_needs_an_explicit_inverse() {
    let e = Expr::parse("x*x+x").unwrap();
    assert!(!e.invertible());
    assert!(matches!(
        Scaling::formula("x*x+x", None).compile(),
        Err(Error::Formula(_))
    ));
    assert!(Scaling::formula("x*x+x", Some("x")).compile().is_ok());
}

#[test]
fn unsupported_formula_text_is_refused() {
    for text in ["", "x+", "(x", "sin(x)", "x % 2", "x y"] {
        assert!(Expr::parse(text).is_err(), "{text}");
    }
}

#[test]
fn a_zero_factor_is_refused() {
    let s = Scaling::Linear {
        factor: 0.0,
        offset: 1.0,
    };
    assert!(s.compile().is_err());
}

#[test]
fn a_formula_scaling_writes_through_its_inverse() {
    let mut p = scalar("t", 0, DataType::I16, Endian::Big);
    p.scaling = Scaling::formula("(x/4)-48", None);
    let def = definition(vec![p]);
    let mut image = vec![0u8; 2];
    write(&def, &mut image, "t", &[-50.0]).unwrap();
    assert_eq!(image, (-8i16).to_be_bytes());
    assert_eq!(read_values(&def, &image, "t").unwrap(), vec![-50.0]);
}

#[test]
fn an_explicit_to_raw_formula_is_used_for_writes() {
    let mut p = scalar("b", 0, DataType::U8, Endian::Big);
    p.scaling = Scaling::formula("(x*.15469416)-14.6959452", Some("(x+14.6959452)/.15469416"));
    let def = definition(vec![p]);
    let mut image = vec![0u8; 1];
    write(&def, &mut image, "b", &[0.0]).unwrap();
    assert_eq!(image, vec![95]);
}
