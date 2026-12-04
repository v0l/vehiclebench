use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};
use vehiclebench_mcp::{Server, TOOLS};

async fn client(sim_only: bool) -> RunningService<RoleClient, ()> {
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let running = Server::new(sim_only).serve(a).await.expect("serve");
        let _ = running.waiting().await;
    });
    ().serve(b).await.expect("client handshake")
}

async fn call(
    c: &RunningService<RoleClient, ()>,
    name: &'static str,
    args: Value,
) -> Result<CallToolResult, rmcp::service::ServiceError> {
    let mut p = CallToolRequestParams::new(name);
    if let Value::Object(m) = args {
        p = p.with_arguments(m);
    }
    c.call_tool(p).await
}

async fn ok(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> Value {
    let r = call(c, name, args)
        .await
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(r.is_error, Some(false), "{name}: {r:?}");
    r.structured_content.expect("structured content")
}

async fn connected(link: &str) -> RunningService<RoleClient, ()> {
    let c = client(true).await;
    ok(&c, "connect", json!({"link": link})).await;
    c
}

#[tokio::test]
async fn lists_every_tool_with_an_object_schema_and_read_only_hint() {
    let c = client(true).await;
    let tools = c.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), TOOLS.len());
    for t in &tools {
        assert_eq!(
            t.input_schema.get("type").and_then(Value::as_str),
            Some("object"),
            "{}",
            t.name
        );
        assert!(
            t.description.as_deref().is_some_and(|d| d.len() > 20),
            "{}",
            t.name
        );
        let hints = t.annotations.as_ref().expect("annotations");
        assert_eq!(hints.read_only_hint, Some(true), "{}", t.name);
        assert_eq!(hints.destructive_hint, Some(false), "{}", t.name);
    }
    for want in [
        "list_adapters",
        "connect",
        "disconnect",
        "adapter_info",
        "scan",
        "read_vin",
        "read_dtc",
        "freeze_frame",
        "readiness",
        "live_data",
        "modules",
        "battery",
        "decode_dtc",
        "search_dtc",
        "replay_session",
        "record_start",
        "record_stop",
    ] {
        assert!(tools.iter().any(|t| t.name == want), "missing {want}");
    }
}

#[tokio::test]
async fn the_tool_list_has_no_write_tool_and_the_instructions_say_writes_are_off() {
    let c = client(true).await;
    let tools = c.list_all_tools().await.unwrap();
    let banned = [
        "clear",
        "write",
        "flash",
        "code",
        "adapt",
        "routine",
        "control",
        "actuate",
        "reset",
        "program",
        "unlock",
        "security",
        "erase",
        "set",
        "send",
        "request",
        "calibrate",
    ];
    for t in &tools {
        for part in t.name.split('_') {
            assert!(
                !banned.contains(&part),
                "{} looks like a write tool",
                t.name
            );
        }
    }
    let info = c.peer_info().expect("server info");
    let text = info.instructions.clone().unwrap_or_default();
    assert!(text.contains("writes are off"), "{text}");
}

#[tokio::test]
async fn connect_twice_is_refused_and_disconnect_frees_the_slot() {
    let c = client(true).await;
    ok(&c, "connect", json!({"link": "sim"})).await;
    let second = call(&c, "connect", json!({"link": "sim"})).await.unwrap();
    assert_eq!(second.is_error, Some(true));
    let text = second.structured_content.unwrap()["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("already connected"), "{text}");
    ok(&c, "disconnect", json!({})).await;
    ok(&c, "connect", json!({"link": "sim"})).await;
}

#[tokio::test]
async fn tools_that_need_a_connection_say_so() {
    let c = client(true).await;
    let r = call(&c, "scan", json!({})).await.unwrap();
    assert_eq!(r.is_error, Some(true));
    let text = r.structured_content.unwrap()["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("not connected"), "{text}");
}

#[tokio::test]
async fn a_sim_server_refuses_real_links() {
    let c = client(true).await;
    let r = call(&c, "connect", json!({"link": "tcp:192.168.0.10:35000"}))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    let text = r.structured_content.unwrap()["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("--sim"), "{text}");
}

#[tokio::test]
async fn bad_arguments_give_a_clear_error() {
    let c = connected("sim").await;
    for (name, args) in [
        ("live_data", json!({"pids": ["ZZ"]})),
        ("live_data", json!({"pids": ["0C"], "samples": 500})),
        ("live_data", json!({"pids": []})),
        ("live_data", json!({"pids": ["0C"], "bogus": 1})),
        ("decode_dtc", json!({"code": "hello"})),
        ("connect", json!({})),
    ] {
        let e = call(&c, name, args.clone())
            .await
            .expect_err(&format!("{name} {args}"));
        let text = e.to_string();
        assert!(
            text.contains("samples")
                || text.contains("PID")
                || text.contains("pids")
                || text.contains("trouble code")
                || text.contains("bad arguments"),
            "{name}: {text}"
        );
    }
    assert!(call(&c, "no_such_tool", json!({})).await.is_err());
}

#[tokio::test]
async fn read_tools_work_on_the_simulator() {
    let c = connected("sim").await;
    let info = ok(&c, "adapter_info", json!({})).await;
    assert_eq!(info["verdict"], "looks_genuine");
    assert!(info["checks"].as_array().unwrap().len() > 2);

    let scan = ok(&c, "scan", json!({})).await;
    assert!(!scan["modules"].as_array().unwrap().is_empty());
    assert!(scan["supported_pids"].as_array().unwrap().len() > 5);

    let vin = ok(&c, "read_vin", json!({})).await;
    assert_eq!(vin["vin"].as_str().unwrap().len(), 17);

    let dtc = ok(&c, "read_dtc", json!({})).await;
    let stored = dtc["stored"].as_array().unwrap();
    assert!(!stored.is_empty());
    let first = &stored[0]["codes"][0];
    assert!(first["source"].as_str().unwrap().contains("vehiclebench"));
    assert!(first["licence"].as_str().unwrap().contains("GPL"));
    assert!(!first["meaning"].as_str().unwrap().is_empty());

    let freeze = ok(&c, "freeze_frame", json!({})).await;
    assert!(freeze["frames"].is_array());

    let ready = ok(&c, "readiness", json!({})).await;
    assert!(!ready["ecus"].as_array().unwrap().is_empty());

    let live = ok(
        &c,
        "live_data",
        json!({"pids": ["0C", "Engine coolant temperature"], "samples": 2, "interval_ms": 100}),
    )
    .await;
    let rounds = live["rounds"].as_array().unwrap();
    assert_eq!(rounds.len(), 2);
    assert_eq!(rounds[0]["readings"].as_array().unwrap().len(), 2);
    assert_eq!(rounds[0]["readings"][0]["pid"], "0C");
}

#[tokio::test]
async fn the_summary_is_one_text_line_beside_the_json() {
    let c = connected("sim").await;
    let r = call(&c, "read_vin", json!({})).await.unwrap();
    assert_eq!(r.content.len(), 1);
    let text = serde_json::to_value(&r.content[0]).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.starts_with("VIN "), "{text}");
    assert!(!text.contains('\n'));
}

#[tokio::test]
async fn modules_and_battery_work_on_a_simulated_network() {
    let c = connected("sim-net:kia-egmp").await;
    let m = ok(&c, "modules", json!({"skip_sweep_29": true})).await;
    assert!(!m["modules"].as_array().unwrap().is_empty());
    let b = ok(&c, "battery", json!({"car": "kia-egmp"})).await;
    assert!(b["summary"]["soc_display_percent"].is_number(), "{b}");
    let bad = call(&c, "battery", json!({"car": "nope"})).await;
    assert!(bad.is_err());
    ok(&c, "read_vin", json!({})).await;
}

#[tokio::test]
async fn decode_and_search_need_no_connection_and_name_source_and_licence() {
    let c = client(true).await;
    let d = ok(&c, "decode_dtc", json!({"code": "P0301"})).await;
    assert_eq!(d["code"], "P0301");
    assert!(
        d["meaning"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("cylinder 1")
    );
    assert!(d["source"].as_str().unwrap().contains("J2012"));
    assert!(d["licence"].as_str().unwrap().contains("GPL"));
    let s = ok(&c, "search_dtc", json!({"query": "misfire", "limit": 3})).await;
    assert!(s["total"].as_u64().unwrap() >= 1);
    assert!(s["results"].as_array().unwrap().len() <= 3);
    assert!(s["licence"].is_string());
}

#[tokio::test]
async fn record_then_replay_round_trips_a_session() {
    let c = connected("sim").await;
    ok(&c, "record_start", json!({})).await;
    ok(&c, "read_vin", json!({})).await;
    ok(&c, "read_dtc", json!({})).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.log");
    let stop = ok(&c, "record_stop", json!({"path": path.to_str().unwrap()})).await;
    assert!(stop["line_count"].as_u64().unwrap() > 4);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("scrubbed"));
    assert!(text.contains("> 0902"));
    let again = call(&c, "record_stop", json!({})).await.unwrap();
    assert_eq!(again.is_error, Some(true));
    let clash = call(&c, "record_stop", json!({"path": path.to_str().unwrap()}))
        .await
        .unwrap();
    assert_eq!(clash.is_error, Some(true));
    ok(&c, "disconnect", json!({})).await;

    let replay = ok(
        &c,
        "replay_session",
        json!({"path": path.to_str().unwrap()}),
    )
    .await;
    assert!(replay["vin"].is_string(), "{replay}");
    assert!(replay["stored"].is_array());
}

#[tokio::test]
async fn xtool_sim_connects_and_scans_with_no_car() {
    let c = connected("xtool:sim").await;
    let info = ok(&c, "adapter_info", json!({})).await;
    assert!(
        info["title"].as_str().is_some_and(|t| !t.is_empty()),
        "{info}"
    );
    let scan = ok(&c, "scan", json!({})).await;
    assert!(!scan["modules"].as_array().unwrap().is_empty(), "{scan}");
    assert!(scan["supported_pids"].as_array().unwrap().len() > 3);
    let vin = ok(&c, "read_vin", json!({})).await;
    assert_eq!(vin["vin"].as_str().unwrap().len(), 17);
    let dtc = ok(&c, "read_dtc", json!({})).await;
    assert!(dtc["stored"].is_array());
    let live = ok(&c, "live_data", json!({"pids": ["0C"]})).await;
    assert_eq!(live["rounds"][0]["readings"][0]["pid"], "0C");
    ok(&c, "disconnect", json!({})).await;
}

#[tokio::test]
async fn xtool_sim_runs_modules_and_battery_on_an_ev_network() {
    let c = connected("xtool:sim:kia-egmp").await;
    let m = ok(&c, "modules", json!({"skip_sweep_29": true})).await;
    assert!(!m["modules"].as_array().unwrap().is_empty());
    let b = ok(&c, "battery", json!({"car": "kia-egmp"})).await;
    assert!(b["summary"]["soc_display_percent"].is_number(), "{b}");
}

#[tokio::test]
async fn doip_sim_connects_and_reads_codes() {
    let c = connected("doip:sim").await;
    let scan = ok(&c, "scan", json!({})).await;
    assert!(!scan["modules"].as_array().unwrap().is_empty(), "{scan}");
    let dtc = ok(&c, "read_dtc", json!({})).await;
    assert!(dtc["stored"].is_array());
}

#[tokio::test]
async fn real_link_forms_are_refused_under_sim_and_bad_ones_get_the_cli_errors() {
    let c = client(true).await;
    for link in [
        "j2534:Some Device",
        "ble:vLinker",
        "socketcan:can0",
        "gsusb:",
        "xtool:/dev/rfcomm0",
        "doip:192.168.0.5",
        "kline:/dev/ttyUSB0",
    ] {
        let r = call(&c, "connect", json!({"link": link})).await.unwrap();
        assert_eq!(r.is_error, Some(true), "{link}");
        let text = r.structured_content.unwrap()["error"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(text.contains("--sim"), "{link}: {text}");
    }
    let bad = call(&c, "connect", json!({"link": "xtool:"})).await;
    assert!(bad.unwrap_err().to_string().contains("xtool needs a port"));
    let unknown = call(&c, "connect", json!({"link": "bogus:1"})).await;
    assert!(unknown.unwrap_err().to_string().contains("unknown link"));
}

#[tokio::test]
async fn a_ble_link_is_attempted_not_rejected_as_unsupported() {
    let c = client(false).await;
    let r = call(&c, "connect", json!({"link": "ble:nothing-here"}))
        .await
        .unwrap();
    assert_eq!(r.is_error, Some(true));
    let text = r.structured_content.unwrap()["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.starts_with("could not connect"), "{text}");
    assert!(!text.contains("not served"), "{text}");
}

#[tokio::test]
async fn list_adapters_offers_simulators_and_connects_nothing() {
    let c = client(true).await;
    let l = ok(&c, "list_adapters", json!({})).await;
    let list = l["adapters"].as_array().unwrap();
    assert!(
        list.iter()
            .any(|a| a["link"] == "sim" && a["connect_supported"] == true)
    );
    assert!(list.iter().all(|a| a["kind"] == "simulator"));
    assert!(
        list.iter()
            .any(|a| a["link"] == "xtool:sim" && a["connect_supported"] == true)
    );
}
