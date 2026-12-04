# MCP server

`vehiclebench mcp serve` lets an agent drive vehiclebench through the Model Context Protocol. It is built on the rmcp crate (version 3.2) and lives in `crates/mcp`, with no dependency on the app, so it runs headless on Linux, Windows and macOS. The Android build does not include it.

Every tool is read only. Writes are off: no tool clears codes, runs a routine, writes by identifier, codes, adapts or flashes. A test checks that the tool list holds no such tool, and the server says so in its instructions. A later change can add writes behind the write gate and its per control unit confirmation.

## Running it

Stdio, for an agent that starts the server as a child process:

```sh
vehiclebench mcp serve
```

Streamable HTTP at `http://ADDR/mcp`:

```sh
vehiclebench mcp serve --http 127.0.0.1:7878
```

Flags:

| Flag | Meaning |
|---|---|
| `--sim` | only open simulated links (`sim`, `sim-net`, `replay`) and list no hardware, for agents and CI with no car |
| `--http ADDR` | serve HTTP instead of stdio |
| `--allow-remote` | allow a non loopback `--http` address |

A non loopback address is refused unless `--allow-remote` is given and `VEHICLEBENCH_MCP_TOKEN` is set. Every HTTP request must then send `Authorization: Bearer <token>`. On loopback the token is optional, and if it is set it is checked too. The server answers only requests whose Host header is loopback unless it is bound remotely.

Build choice: the CLI feature `mcp` is on by default so released binaries carry both transports. `cargo build -p vehiclebench --no-default-features` leaves the server out. In the crate, the `http` feature adds axum and the HTTP transport, and stdio is always on.

## Links

`connect` takes the same link strings as the CLI `--link` option, opened by the shared `crates/linkopen` crate, with the same errors: `sim[:PROFILE[:BUS]]`, `sim-net:NETWORK[:PROFILE]`, `replay:FILE`, `tcp:HOST[:PORT]`, `serial:PATH[@BAUD]`, `ble:NAME_OR_ADDRESS` (needs a build with the `ble` feature), `xtool:PATH`, `xtool:ble:NAME` and `xtool:sim[:NETWORK]`, `j2534:NAME`, `gsusb:[SERIAL]`, `slcan:PORT`, `socketcan:IFACE`, `doip:ADDRESS` and `doip:sim`. A K-line cable link is refused because it carries only the kwp commands, which this server does not serve. Under `--sim` only simulated links open: `sim`, `sim-net`, `replay`, `xtool:sim`, `doip:sim`, `sim-net-can` and `j2534:sim`.

## Pacing and trouble

One request runs at a time. Reads are spaced at least 60 ms apart, `live_data` takes at most 8 PIDs and 10 rounds with 100 to 2000 ms between rounds, and a second call while one runs returns a busy error. The first link level trouble (timeout, bus fault, unrecognised device) closes the connection.

## Tools

See `skills/vehiclebench/SKILL.md` for the table, a worked example and the agent rules.

## Client config

```json
{
  "mcpServers": {
    "vehiclebench": {
      "command": "vehiclebench",
      "args": ["mcp", "serve", "--sim"]
    }
  }
}
```

For HTTP use `"url": "http://127.0.0.1:7878/mcp"` and, for a remote bind, `"headers": {"Authorization": "Bearer <token>"}`.

## Tests

`cargo test -p vehiclebench-mcp` runs an in memory client against the handler, and the HTTP transport on an ephemeral loopback port with a real handshake, a token check and the bind refusals. `cargo test -p vehiclebench --test mcp_stdio` spawns the built binary with `mcp serve --sim` and speaks JSON-RPC over its stdin.
