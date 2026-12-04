---
name: vehiclebench
description: Read a vehicle's fault codes, VIN, readiness and live data through the vehiclebench MCP server, on a real adapter or on the built in simulator. Use when asked to scan a car, read or explain trouble codes, watch live PIDs, check an adapter, or test diagnostics with no car. The tools are read only: nothing can be cleared, coded or flashed through them.
---

# vehiclebench

`vehiclebench mcp serve` is an MCP server with read only tools. Writes are off: there is no tool to clear codes, run a routine, write by identifier, code, adapt or flash, and none will appear without an explicit confirmation design. If the user asks for a write, say it is not available here and point to the vehiclebench app or CLI, which gate writes behind a per control unit confirmation.

## Config

Stdio, the agent starts it as a child process:

```json
{
  "mcpServers": {
    "vehiclebench": {
      "command": "vehiclebench",
      "args": ["mcp", "serve"]
    }
  }
}
```

Add `"--sim"` to `args` to work with no car: only simulated links open (`sim`, `sim-net`, `xtool:sim`, `doip:sim`, `replay`) and no hardware is listed.

Streamable HTTP, on loopback by default:

```sh
vehiclebench mcp serve --http 127.0.0.1:7878
```

```json
{
  "mcpServers": {
    "vehiclebench": {
      "url": "http://127.0.0.1:7878/mcp"
    }
  }
}
```

A non loopback address needs `--allow-remote` and a bearer token in the environment variable `VEHICLEBENCH_MCP_TOKEN`; the server refuses to start without it. Every request must then carry the header, so the client config gets `"headers": {"Authorization": "Bearer <token>"}`. Never print the token or put it on a command line.

## Tools

| Tool | Does |
|---|---|
| `list_adapters` | serial, Bluetooth serial, SocketCAN, J2534, gs_usb and simulator options, with the link text for `connect`. Sends nothing |
| `connect` | open one link, `link` as for the CLI: `sim`, `sim-net:petrol`, `xtool:sim`, `replay:FILE`, `tcp:192.168.0.10:35000`, `serial:/dev/ttyUSB0@38400`, `ble:NAME`, `xtool:/dev/rfcomm0`, `xtool:ble:A30M`, `j2534:NAME`, `socketcan:can0`, `gsusb:`, `doip:ADDRESS` |
| `disconnect` | close the link |
| `adapter_info` | chip, voltage, the clone verdict and each check |
| `scan` | protocol, control units that answer, supported PIDs |
| `read_vin` | the VIN |
| `read_dtc` | stored, pending and permanent codes per control unit, each with meaning, source and licence |
| `freeze_frame` | each stored code with its freeze frame |
| `readiness` | warning lamp, code count, monitors complete or not |
| `live_data` | named PIDs, `samples` 1 to 10, `interval_ms` 100 to 2000, at most 8 PIDs |
| `modules` | the standard sweep of every control unit with identity and fault count |
| `battery` | the EV battery summary for `kia-egmp` or `vw-meb` |
| `decode_dtc`, `search_dtc` | explain a code or find codes by words, no connection needed |
| `replay_session` | play a recorded log through scan, VIN and codes, no car |
| `record_start`, `record_stop` | keep the adapter lines, optionally save a scrubbed `.log` |

Each answer is structured JSON plus a one line summary. A failure to read comes back as an error result with the reason, not as a crash.

## Worked example against the simulator

1. `connect` with `{"link": "sim-net:petrol"}`.
2. `scan`: two control units, ten supported PIDs.
3. `read_dtc`: three stored, one pending and one permanent code, for example P0301 with its meaning.
4. `live_data` with `{"pids": ["0C", "Engine coolant temperature"], "samples": 2}`.
5. `disconnect`.

## Safety rules

- One connection at a time. A second `connect` is refused until `disconnect`.
- Requests go to the adapter one at a time, paced. A second call while one runs gets a busy error: wait, do not retry in a loop.
- The first sign of trouble on the link (timeout, bus fault, unrecognised device) closes the connection. Tell the user and ask before reconnecting.
- Do not tell the user a function worked unless a tool returned the control unit's reply.
- The VIN may be shown. Do not ask for or store account keys, serial numbers or adapter pairing codes.
- Code text comes from our own generic table (source and licence are in each answer). Maker text appears only when the user imported a make pack. Say which when explaining a code.
- Recorded logs are scrubbed of VIN and serial numbers before saving, but check before sharing one.
