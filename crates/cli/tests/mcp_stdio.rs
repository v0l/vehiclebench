#![cfg(feature = "mcp")]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn exchange(stdin: &mut impl Write, out: &mut impl BufRead, request: Value) -> Value {
    writeln!(stdin, "{request}").unwrap();
    stdin.flush().unwrap();
    loop {
        let mut line = String::new();
        assert!(
            out.read_line(&mut line).unwrap() > 0,
            "server closed stdout"
        );
        let v: Value = serde_json::from_str(line.trim()).expect("a JSON line");
        if v.get("id") == request.get("id") {
            return v;
        }
    }
}

#[test]
fn mcp_serve_sim_answers_initialize_tools_list_and_a_call_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .args(["mcp", "serve", "--sim"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn vehiclebench");
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());

    let init = exchange(
        &mut stdin,
        &mut out,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "0"}
        }}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "vehiclebench");
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("writes are off")
    );
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .unwrap();

    let list = exchange(
        &mut stdin,
        &mut out,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    );
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"scan") && names.contains(&"read_dtc"));

    let call = exchange(
        &mut stdin,
        &mut out,
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "connect", "arguments": {"link": "sim"}}}),
    );
    assert_eq!(call["result"]["isError"], false, "{call}");

    drop(stdin);
    let _ = child.wait();
}

#[test]
fn mcp_serve_sim_connects_to_the_xtool_simulator_and_scans_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .args(["mcp", "serve", "--sim"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn vehiclebench");
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    exchange(
        &mut stdin,
        &mut out,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "0"}
        }}),
    );
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .unwrap();
    let connect = exchange(
        &mut stdin,
        &mut out,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "connect", "arguments": {"link": "xtool:sim"}}}),
    );
    assert_eq!(connect["result"]["isError"], false, "{connect}");
    let scan = exchange(
        &mut stdin,
        &mut out,
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "scan", "arguments": {}}}),
    );
    assert_eq!(scan["result"]["isError"], false, "{scan}");
    assert!(
        !scan["result"]["structuredContent"]["modules"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    drop(stdin);
    let _ = child.wait();
}

#[test]
fn mcp_http_on_a_remote_address_without_a_token_exits_with_an_error() {
    let o = Command::new(env!("CARGO_BIN_EXE_vehiclebench"))
        .args([
            "mcp",
            "serve",
            "--sim",
            "--http",
            "0.0.0.0:0",
            "--allow-remote",
        ])
        .env_remove("VEHICLEBENCH_MCP_TOKEN")
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("VEHICLEBENCH_MCP_TOKEN"));
}
