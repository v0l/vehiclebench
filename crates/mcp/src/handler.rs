use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, InitializeResult, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};

use crate::tools::{Core, Fail, INSTRUCTIONS, TOOLS};

#[derive(Clone)]
pub struct Server {
    core: Arc<Core>,
}

impl Server {
    pub fn new(sim_only: bool) -> Self {
        Server {
            core: Arc::new(Core::new(sim_only)),
        }
    }

    pub fn tool_list() -> Vec<rmcp::model::Tool> {
        TOOLS
            .iter()
            .map(|t| {
                rmcp::model::Tool::new(t.name, t.about, (t.schema)()).with_annotations(
                    ToolAnnotations::new()
                        .read_only(true)
                        .destructive(false)
                        .idempotent(true),
                )
            })
            .collect()
    }
}

impl ServerHandler for Server {
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(Self::tool_list()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.to_string();
        if !TOOLS.iter().any(|t| t.name == name) {
            return Err(ErrorData::invalid_params(
                format!("no tool named {name}"),
                None,
            ));
        }
        let args = request.arguments.map(Value::Object).unwrap_or(Value::Null);
        let core = self.core.clone();
        let done = tokio::task::spawn_blocking(move || core.call(&name, &args))
            .await
            .map_err(|e| ErrorData::internal_error(format!("tool task failed: {e}"), None))?;
        match done {
            Ok(out) => {
                let mut result = CallToolResult::structured(out.data);
                result.content = vec![ContentBlock::text(out.summary)];
                Ok(result.into())
            }
            Err(Fail::BadArgs(m)) => Err(ErrorData::invalid_params(m, None)),
            Err(f) => {
                let message = f.message();
                let mut result = CallToolResult::structured_error(json!({"error": message}));
                result.content = vec![ContentBlock::text(format!("error: {message}"))];
                Ok(result.into())
            }
        }
    }

    fn get_info(&self) -> InitializeResult {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "vehiclebench",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }
}

pub async fn serve_stdio(server: Server) -> Result<(), String> {
    let running = server
        .serve(rmcp::transport::io::stdio())
        .await
        .map_err(|e| e.to_string())?;
    running.waiting().await.map_err(|e| e.to_string())?;
    Ok(())
}
