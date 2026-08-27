# Gateway `/ws/v2` implementation

## Status: `implemented / live-verified on demo`

The optional `gateway-ws` Cargo feature ships a Rust client for the gateway's
`/ws/v2` stream. Unlike `/manager/ws/v1`, this endpoint is **already deployed
and serving**, so account state and market data are reachable today.

```toml
rtx5-sdk = { version = "0.2.0", features = ["gateway-ws"] }
```

Verified on the ORRNN demo host on 2026-08-27: upgrade returns `101`, the
capability handshake arrives, subscriptions are acknowledged, and tick and
candle payloads stream continuously. It has **not** been verified against the
Achiever deployment; that runs the same source but its JWT configuration and
environment flags were not inspected.

## Why this exists

RTX5 exposes four WebSocket surfaces. They are different services with
different credentials and different guarantees, and they are easy to confuse.

| | `feed` | `gateway-ws` | `websocket-v1` | legacy `/On*` |
|---|---|---|---|---|
| service | bridge | gateway | manager backend | manager backend |
| path | `/ws/feed` | `/ws/v2` | `/manager/ws/v1` | `/OnTick`, `/OnPositionUpdate`, … |
| credential | `X-Broker-Token` header | `Authorization: Bearer` JWT | `__Host-rtx5_manager_access` cookie | `?id=<token>` query |
| positions | no | **yes** | yes | yes |
| account | no | **yes** | yes | yes |
| metrics | no | **yes** | no | yes |
| deals | no | **no** | yes | yes |
| quotes / candles | yes | yes | ticks only | yes |
| delivery sequence | no | no | yes | no |
| replay | no | no | no (reconcile-only) | no |
| deployed | yes | **yes** | no (`404`) | behind `RTX5_ENABLE_LEGACY_WS_QUERY_AUTH` |

`gateway-ws` is the widest surface that is actually deployed. It does not
replace `/manager/ws/v1`: it has no delivery sequence and no deal stream. It
does mean a consumer needing positions, account, metrics, ticks, and candles
does not have to wait for the manager contract to ship.

The SDK will never call the legacy `/On*` routes. They take the manager access
token in the URL, which leaks through proxies, access logs, telemetry, traces,
and errors. Those routes are now also gated behind
`RTX5_ENABLE_LEGACY_WS_QUERY_AUTH=true`, so on a default deployment they are not
registered at all.

## Protocol

Derived from `services/gateway/ws/hub.go` and `ws/calculations.go`, then
confirmed against a live server.

### Handshake

```
GET /ws/v2
Authorization: Bearer <jwt>        # optional
```

The gateway also accepts `?token=<jwt>`. **This client never uses that form.**

Connecting **without** a token succeeds. The server keeps the connection with
`nil` claims and serves public channels only — it does not reject the upgrade.
An unauthenticated client therefore looks healthy while silently missing every
account channel, so this SDK refuses account subscriptions locally instead of
relying on the asynchronous server error.

Immediately after upgrade the gateway sends one capability frame:

```json
{"type":"capabilities_v1","version":1,
 "capabilities":{"place_order_v1":{"enabled":false,"reason":"FEATURE_DISABLED",
                                   "rest_fallback":"/api/v2/orders", ...}},
 "server_time":"2026-08-27T12:19:15Z"}
```

### Client to server

Exactly one JSON object per frame, at most 64 KiB. The server decodes with
`DisallowUnknownFields`, so **an extra key makes it drop the frame silently**.
Send only these two:

```json
{"action":"subscribe","channel":"positions.10019"}
{"action":"unsubscribe","channel":"positions.10019"}
```

`type` is accepted as a fallback when `action` is absent; this client always
sends `action`.

### Server to client

| Shape | Meaning |
|---|---|
| `{"channel":"…","data":{…}}` | payload for a subscribed channel |
| `{"type":"subscribed","channel":"…"}` | subscription accepted |
| `{"type":"error","channel":"…","message":"…"}` | rejection |
| `{"type":"capabilities_v1",…}` | handshake, once per connection |

There is no `unsubscribed` acknowledgement — the server applies it silently.

### Channels

| Channel | NATS subject | Class |
|---|---|---|
| `positions.<login>` | `rtx5.positions.<login>` | account (JWT) |
| `account.<login>` | `rtx5.accounts.<login>` | account (JWT) |
| `metrics.<login>` | `rtx5.metrics.<login>` | account (JWT) |
| `ticks.<symbol>` | `rtx5.ticks.<symbol>` | public |
| `candles.<symbol>.<tf>` | `rtx5.candles.<symbol>.<tf>` | public |

Note the client spelling `account.<login>` maps to the NATS root `accounts`.

`orders`, `deals`, and `depth` parse but are always answered with
`Channel unavailable: live subscription is not supported`. They are absent from
the SDK's channel type so the mistake is caught at compile time.

Server-side rules the client mirrors so a bad channel fails locally:

- a login must be a **positive decimal**;
- `>`, `*`, and whitespace are rejected before any NATS subscription;
- no channel part may be empty;
- an account channel must be exactly two parts;
- a candle channel must be exactly **three** parts, so a candle symbol may not
  contain `.` — while a tick symbol may, because the server rejoins every part
  after `ticks.`;
- the timeframe allowlist is `1m 5m 15m 30m 1h 4h 1d`.

### Authorization

Account channels are authorized from JWT claims — `role` (`admin`, `manager`,
`trader`) and `broker_id` — against the account's own broker and status. An
account that is unavailable or belongs to another broker is refused with
`Access denied`.

## Usage

```rust
use rtx5_sdk::{GatewayChannel, GatewayMessage, Rtx5Client};

let client = Rtx5Client::builder()
    .base_url(std::env::var("RTX5_BASE_URL")?)
    .gateway_base_url(std::env::var("RTX5_GATEWAY_BASE_URL")?)
    .gateway_bearer_token(std::env::var("RTX5_GATEWAY_BEARER_TOKEN")?)
    .build()?;

let stream = client.gateway_stream().connect().await?;

stream.subscribe(&GatewayChannel::Positions(10019)).await?;
stream.subscribe(&GatewayChannel::Account(10019)).await?;
stream.subscribe(&GatewayChannel::Ticks("EURUSD".into())).await?;
stream.subscribe(&GatewayChannel::Candles("EURUSD".into(), "1m".into())).await?;

while let Some(message) = stream.recv().await? {
    match message {
        GatewayMessage::Data { channel, data } => apply(&channel, &data),
        GatewayMessage::Subscribed { channel } => log_ready(&channel),
        GatewayMessage::Error { channel, message } => log_rejected(&channel, &message),
        GatewayMessage::Capabilities(value) => log_capabilities(&value),
        GatewayMessage::Other(value) => log_unrecognized(&value),
    }
}
```

`subscribe` returning `Ok` means the frame was written, not that the gateway
accepted it. Acceptance arrives later as `Subscribed`; rejection as `Error`.

```env
RTX5_GATEWAY_BASE_URL=https://gateway-or-proxy.example.com
RTX5_GATEWAY_BEARER_TOKEN=replace-in-secret-manager
```

`RTX5_GATEWAY_BASE_URL` must be HTTPS in production; plaintext is rejected
unless the host is loopback or `allow_insecure_http(true)` is set explicitly.
The JWT belongs in a backend secret manager. Only the CRM/AUJ backend holds it;
the browser never connects to the gateway and never receives the token.

## Bootstrap and reconciliation

This stream carries **no delivery sequence, no snapshot/delta marking, and no
replay**. Payloads do include a publisher `sequence` field, but it is a hub
counter shared across subscribers, not a per-scope delivery sequence, and it
cannot be used to detect a gap in one subscription.

The safe sequence is therefore:

1. subscribe;
2. fetch the authoritative REST snapshot (`trading().positions(login)` and the
   account read);
3. apply later events idempotently on top.

Treat a position payload as a delta unless it is explicitly a snapshot. **Never
delete a position because it is absent from an update.** After any reconnect,
transport error, or missed frame, reconcile against REST before trusting later
events. No gap-free, exactly-once, or ordered claim can be made about this
transport.

## Verification

```
cargo test --features gateway-ws
  85 unit + 5 integration + 4 contract, 0 failed
cargo clippy --all-features   0 warnings
cargo fmt --check             clean
```

The five integration tests in `tests/gateway_ws_socket.rs` drive a real local
WebSocket server and assert that the JWT travels as a Bearer header and never
reaches the URL, that an anonymous connection stays usable but refuses account
channels, that control frames carry exactly `action` and `channel`, that data
and error frames decode apart, and that a closed peer fails later calls.

Live check against the demo gateway:

```
connected to ws://127.0.0.1:8090/ws/v2 (authenticated=false)
capabilities: {"type":"capabilities_v1","version":1, ...}
subscribed: ticks.EURUSD
subscribed: candles.EURUSD.1m
ticks.EURUSD:        {"bid":1.16426,"ask":1.16426,"stale":false,"age_ms":808, ...}
candles.EURUSD.1m:   {"open":1.16418,"high":1.16426,"low":1.16418,"close":1.16426, ...}
```

## Open items

- **Account channels are unverified end to end.** The live check ran without a
  JWT, so `positions.*`, `account.*`, and `metrics.*` have been exercised only
  against the local test server, not against a real gateway with real claims.
- **Achiever is unverified.** Same source, but its environment flags and JWT
  issuer were not inspected.
- **Anonymous access is permitted.** A deployment that exposes `/ws/v2`
  publicly serves market data to unauthenticated clients by design. Confirm
  that is intended for each broker before exposing the port.
- **No reconnect policy.** A dropped connection must be re-established and
  re-subscribed by the caller, followed by REST reconciliation.
- **`deals` is not available here.** A consumer that needs deals still depends
  on REST, or on `/manager/ws/v1` once it is deployed.
