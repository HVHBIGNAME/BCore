# Read-only control API

BCore exposes an optional read-only HTTP API for local dashboards and future
mobile clients. It does not execute commands, mutate worlds, or replace the
Minecraft Java protocol.

```powershell
cargo run -p bcore --release -- --control-host 0.0.0.0 --control-port 25575
```

The default bind is `127.0.0.1:25575`. Use an explicit LAN bind only on a
trusted network. There is currently no authentication, TLS, or write endpoint.

| Endpoint | Response |
| --- | --- |
| `GET /health` | Runtime status, Minecraft version and protocol |
| `GET /metrics` | Online players, view distance and shutdown state |
| `GET /players` | Current player names |

All other paths return `404`. Non-GET requests return `405`. The API is a
read-only alpha contract and must gain authentication before internet exposure.
