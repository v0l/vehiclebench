use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header::AUTHORIZATION};
use axum::middleware::{self, Next};
use axum::response::Response;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio_util::sync::CancellationToken;

use crate::handler::Server;

pub const TOKEN_ENV: &str = "VEHICLEBENCH_MCP_TOKEN";

pub struct HttpOptions {
    pub addr: SocketAddr,
    pub allow_remote: bool,
    pub token: Option<String>,
    pub sim_only: bool,
}

pub struct HttpServer {
    pub addr: SocketAddr,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl HttpServer {
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }

    pub async fn wait(self) {
        let _ = self.task.await;
    }

    pub async fn stop(self) {
        self.cancel.cancel();
        let _ = self.task.await;
    }
}

fn loopback(ip: IpAddr) -> bool {
    ip.is_loopback()
}

pub fn check_bind(opts: &HttpOptions) -> Result<(), String> {
    let token_set = opts.token.as_deref().is_some_and(|t| !t.is_empty());
    if loopback(opts.addr.ip()) {
        return Ok(());
    }
    if !opts.allow_remote {
        return Err(format!(
            "{} is not a loopback address. Bind 127.0.0.1, or pass --allow-remote and set {TOKEN_ENV}",
            opts.addr
        ));
    }
    if !token_set {
        return Err(format!(
            "a non loopback bind needs a bearer token in {TOKEN_ENV}, and it is not set"
        ));
    }
    Ok(())
}

async fn require_token(
    State(token): State<Option<Arc<String>>>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if let Some(token) = token {
        let given = request
            .headers()
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        if given != Some(token.as_str()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
    }
    Ok(next.run(request).await)
}

pub async fn serve_http(opts: HttpOptions) -> Result<HttpServer, String> {
    check_bind(&opts)?;
    let listener = tokio::net::TcpListener::bind(opts.addr)
        .await
        .map_err(|e| format!("could not bind {}: {e}", opts.addr))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let cancel = CancellationToken::new();
    let server = Server::new(opts.sim_only);
    let mut config = StreamableHttpServerConfig::default()
        .with_json_response(true)
        .with_legacy_session_mode(false)
        .with_cancellation_token(cancel.child_token());
    if !loopback(addr.ip()) {
        config = config.disable_allowed_hosts();
    }
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let token = opts.token.filter(|t| !t.is_empty()).map(Arc::new);
    let router = axum::Router::new()
        .nest_service("/mcp", service)
        .layer(middleware::from_fn_with_state(token, require_token));
    let stop = cancel.clone();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { stop.cancelled().await })
            .await;
    });
    Ok(HttpServer { addr, cancel, task })
}
