use std::net::SocketAddr;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use vehiclebench_mcp::{HttpOptions, Server, TOKEN_ENV, serve_http, serve_stdio};

#[derive(Args, Clone, Debug)]
pub struct McpArgs {
    #[command(subcommand)]
    pub command: McpCommand,
}

#[derive(Subcommand, Clone, Debug)]
pub enum McpCommand {
    #[command(
        about = "serve the read only MCP tools to an agent: over stdio by default, or over streamable HTTP with --http. Writes are off"
    )]
    Serve {
        #[arg(
            long,
            help = "only open simulated links (sim, sim-net, replay) and list no hardware"
        )]
        sim: bool,
        #[arg(
            long,
            value_name = "ADDR",
            help = "serve streamable HTTP at http://ADDR/mcp, such as 127.0.0.1:7878, instead of stdio"
        )]
        http: Option<SocketAddr>,
        #[arg(
            long,
            help = "allow --http on a non loopback address; needs a bearer token in VEHICLEBENCH_MCP_TOKEN"
        )]
        allow_remote: bool,
    },
}

pub fn run(args: &McpArgs) -> ExitCode {
    let McpCommand::Serve {
        sim,
        http,
        allow_remote,
    } = &args.command;
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result: Result<(), String> = runtime.block_on(async {
        match http {
            None => serve_stdio(Server::new(*sim)).await,
            Some(addr) => {
                let server = serve_http(HttpOptions {
                    addr: *addr,
                    allow_remote: *allow_remote,
                    token: std::env::var(TOKEN_ENV).ok(),
                    sim_only: *sim,
                })
                .await?;
                eprintln!("mcp on {}", server.url());
                server.wait().await;
                Ok(())
            }
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
