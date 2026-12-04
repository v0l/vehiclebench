use can_net_sim::{ModuleKind, Protocol, parse};

const SMALL: &str = r#"
[network]
name = "small"
seed = 7

[[bus]]
name = "main"
bitrate = 500000

[[module]]
name = "engine"
kind = "engine"
request_id = "7E0"
response_id = "7E8"
protocols = ["obd", "uds"]
vin = "SIMNET00000000001"

[[module.signal]]
name = "rpm"
kind = "sine"
min = 800
max = 3000
period_ms = 4000

[[module.pid]]
pid = 0x0C
signal = "rpm"
bytes = 2
scale = 0.25

[[module.did]]
id = "F190"
text = "SIMNET00000000001"

[[module.dtc]]
code = "P0301"
status = 0x2F
"#;

fn errors(text: &str) -> Vec<String> {
    parse(text)
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.to_string())
        .collect()
}

#[test]
fn a_small_network_parses() {
    let net = parse(SMALL).unwrap();
    assert_eq!(net.network.name, "small");
    assert_eq!(net.network.seed, 7);
    let m = &net.modules[0];
    assert_eq!(m.kind, ModuleKind::Engine);
    assert_eq!(m.request().raw(), 0x7E0);
    assert_eq!(m.functional().raw(), 0x7DF);
    assert!(m.speaks(Protocol::Uds));
    assert_eq!(m.pids[0].scale, 0.25);
}

#[test]
fn a_toml_syntax_error_names_its_line() {
    let text = SMALL.replace("kind = \"sine\"", "kind = sine");
    let e = errors(&text);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].starts_with("line 20:"), "{e:?}");
}

#[test]
fn an_unknown_key_names_its_line() {
    let text = SMALL.replace("vin = ", "vim = ");
    let e = errors(&text);
    assert!(
        e[0].starts_with("line 16:") && e[0].contains("vim"),
        "{e:?}"
    );
}

#[test]
fn bad_ids_and_names_are_each_reported_on_their_line() {
    let text = SMALL
        .replace("request_id = \"7E0\"", "request_id = \"7G0\"")
        .replace("pid = 0x0C", "pid = 0x0C\nsignal_x = 1");
    let e = errors(&text);
    assert!(e[0].contains("signal_x"), "{e:?}");
    let text = SMALL.replace("request_id = \"7E0\"", "request_id = \"7G0\"");
    let e = errors(&text);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(
        e[0].starts_with("line 13:") && e[0].contains("7G0"),
        "{e:?}"
    );
}

#[test]
fn semantic_errors_are_all_listed_with_lines() {
    let text = SMALL
        .replace("signal = \"rpm\"", "signal = \"speed\"")
        .replace("code = \"P0301\"", "code = \"X0301\"")
        .replace("vin = \"SIMNET00000000001\"", "vin = \"SHORT\"");
    let e = errors(&text);
    assert_eq!(e.len(), 3, "{e:?}");
    assert!(
        e[0].starts_with("line 16:") && e[0].contains("17 characters"),
        "{e:?}"
    );
    assert!(
        e[1].starts_with("line 27:") && e[1].contains("\"speed\""),
        "{e:?}"
    );
    assert!(
        e[2].starts_with("line 36:") && e[2].contains("X0301"),
        "{e:?}"
    );
}

#[test]
fn a_formula_that_disagrees_with_j1979_is_refused() {
    let text = SMALL.replace("scale = 0.25", "scale = 1.0");
    let e = errors(&text);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(
        e[0].starts_with("line 29:") && e[0].contains("Engine speed"),
        "{e:?}"
    );
}

#[test]
fn duplicate_response_ids_and_maker_style_keys_are_refused() {
    let text = format!(
        "{SMALL}\n[[module]]\nname = \"gearbox\"\nkind = \"transmission\"\nrequest_id = \"7E1\"\nresponse_id = \"7E8\"\n[module.security]\nalgorithm = \"maker\"\n"
    );
    let e = errors(&text);
    assert_eq!(e.len(), 2, "{e:?}");
    assert!(e[0].contains("simulator algorithms"), "{e:?}");
    assert!(e[1].contains("already used by \"engine\""), "{e:?}");
}

#[test]
fn the_readme_example_parses() {
    let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md"))
        .unwrap()
        .replace("\r\n", "\n");
    readme_example(&readme);
}

#[test]
fn the_readme_example_parses_with_windows_line_endings() {
    let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md"))
        .unwrap()
        .replace("\r\n", "\n")
        .replace('\n', "\r\n");
    assert!(readme.contains("\r\n"));
    readme_example(&readme.replace("\r\n", "\n"));
    let body = readme_block(&readme);
    let net = parse(&body).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(net.modules[0].broadcasts.len(), 1);
}

fn readme_block(readme: &str) -> String {
    let start = readme.find("### Writing a network file").unwrap();
    let after = readme[start..].split("```toml").nth(1).unwrap();
    after
        .trim_start_matches('\r')
        .trim_start_matches('\n')
        .split("```")
        .next()
        .unwrap()
        .to_string()
}

fn readme_example(readme: &str) {
    let body = readme_block(readme);
    let net = parse(&body).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(net.modules[0].broadcasts.len(), 1);
}

#[test]
fn an_empty_file_has_no_modules() {
    let e = errors("");
    assert_eq!(e, vec!["the network has no [[module]]".to_string()]);
}

#[test]
fn readiness_and_tests_parse_and_bad_ones_are_named() {
    let good = format!(
        "{SMALL}freeze = [{{ pid = 0x0C, value = 900 }}]\n[module.readiness]\nignition = \"compression\"\nsupported = [\"misfire\", \"pm filter\"]\nincomplete = [\"pm filter\"]\n[[module.test]]\nmid = 0x21\ntid = 0x81\nuas = 0x96\nvalue = -12.5\nmin = -40\nmax = 50\n"
    );
    let net = parse(&good).unwrap_or_else(|e| panic!("{e:?}"));
    let m = &net.modules[0];
    assert_eq!(m.tests.len(), 1);
    assert_eq!(
        m.readiness.as_ref().unwrap().setup().ignition,
        obd::Ignition::Compression
    );
    let bad = good
        .replace(
            "\"misfire\", \"pm filter\"]",
            "\"misfire\", \"catalyst\", \"warp\"]",
        )
        .replace("uas = 0x96", "uas = 0x2E")
        .replace("pid = 0x0C, value = 900", "pid = 0x02, value = 1");
    let e = errors(&bad);
    assert_eq!(e.len(), 5, "{e:?}");
    let all = e.join("\n");
    assert!(all.contains("freeze PID 02 has no formula"), "{all}");
    assert!(
        all.contains("\"catalyst\" is not a monitor of a compression engine"),
        "{all}"
    );
    assert!(all.contains("\"warp\" is not a monitor"), "{all}");
    assert!(
        all.contains("incomplete \"pm filter\" is not in supported"),
        "{all}"
    );
    assert!(
        all.contains("unit and scaling id 2E is not in the SAE J1979 table"),
        "{all}"
    );
    let overflow = good.replace("value = -12.5", "value = -5000");
    let e = errors(&overflow);
    assert!(
        e[0].contains("value -5000 does not fit unit and scaling id 96 (signed C)"),
        "{e:?}"
    );
}
