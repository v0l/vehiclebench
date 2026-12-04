use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use vehiclebench_mcp::{HttpOptions, check_bind, serve_http};

fn opts(addr: &str, remote: bool, token: Option<&str>) -> HttpOptions {
    HttpOptions {
        addr: addr.parse().unwrap(),
        allow_remote: remote,
        token: token.map(String::from),
        sim_only: true,
    }
}

#[tokio::test]
async fn http_handshake_and_a_tool_call_on_an_ephemeral_loopback_port() {
    let server = serve_http(opts("127.0.0.1:0", false, None)).await.unwrap();
    assert!(server.addr.ip().is_loopback());
    let transport = StreamableHttpClientTransport::from_uri(server.url());
    let client = ().serve(transport).await.expect("handshake");
    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "scan"));
    let r = client
        .call_tool(
            CallToolRequestParams::new("decode_dtc").with_arguments(
                serde_json::json!({"code": "P0420"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(r.structured_content.unwrap()["code"], "P0420");
    drop(client);
    server.stop().await;
}

#[test]
fn a_non_loopback_bind_is_refused_without_allow_remote_or_without_a_token() {
    let e = check_bind(&opts("0.0.0.0:7777", false, Some("t"))).unwrap_err();
    assert!(e.contains("--allow-remote"), "{e}");
    let e = check_bind(&opts("0.0.0.0:7777", true, None)).unwrap_err();
    assert!(e.contains("VEHICLEBENCH_MCP_TOKEN"), "{e}");
    let e = check_bind(&opts("0.0.0.0:7777", true, Some(""))).unwrap_err();
    assert!(e.contains("VEHICLEBENCH_MCP_TOKEN"), "{e}");
    assert!(check_bind(&opts("0.0.0.0:7777", true, Some("t"))).is_ok());
    assert!(check_bind(&opts("127.0.0.1:7777", false, None)).is_ok());
    assert!(check_bind(&opts("[::1]:7777", false, None)).is_ok());
}

#[tokio::test]
async fn serve_refuses_a_remote_bind_without_a_token() {
    let e = serve_http(opts("0.0.0.0:0", true, None))
        .await
        .err()
        .expect("refused");
    assert!(e.contains("token"), "{e}");
}

#[tokio::test]
async fn a_token_is_required_on_every_request_and_a_wrong_one_is_refused() {
    let server = serve_http(opts("127.0.0.1:0", false, Some("secret")))
        .await
        .unwrap();

    let none = StreamableHttpClientTransport::from_uri(server.url());
    assert!(().serve(none).await.is_err());

    let wrong = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(server.url()).auth_header("wrong"),
    );
    assert!(().serve(wrong).await.is_err());

    let right = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(server.url()).auth_header("secret"),
    );
    let client = ().serve(right).await.expect("right token");
    assert!(!client.list_all_tools().await.unwrap().is_empty());
    drop(client);
    server.stop().await;
}
