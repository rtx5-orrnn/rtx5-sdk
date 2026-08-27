# RTX5 Manager SDK

Rust SDK for broker CRM integrations with RTX5.

RTX5 is the trading backend. The SDK follows the familiar broker-manager connection model: the CRM backend stores manager credentials, establishes a broker-scoped manager session, then calls account, group, symbol, market-data, trading, finance, and reporting APIs.

## Install

After an approved `v0.2.0` release tag has been created:

```toml
[dependencies]
rtx5-sdk = { git = "https://github.com/rtx5-orrnn/rtx5-sdk.git", tag = "v0.2.0" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

The package metadata is `0.2.0`; this source change does not itself publish the
crate or create a tag. For private broker delivery, pin an approved exact commit
or an existing release tag.

## Quick Start

```rust
use rtx5_sdk::{CreateAccountRequest, Rtx5Client};

#[tokio::main]
async fn main() -> rtx5_sdk::Result<()> {
    let client = Rtx5Client::builder()
        .base_url(std::env::var("RTX5_BASE_URL").unwrap())
        .broker_id(std::env::var("RTX5_BROKER_ID").unwrap())
        .manager_login(std::env::var("RTX5_MANAGER_LOGIN").unwrap())
        .manager_password(std::env::var("RTX5_MANAGER_PASSWORD").unwrap())
        .server(std::env::var("RTX5_SERVER").unwrap())
        .build()?;

    client.connect().await?;

    let account = client.accounts().create_trading_account(CreateAccountRequest {
        // Generate a strong, unique password per account — never ship a literal.
        master_password: std::env::var("RTX5_TRADER_PASSWORD").unwrap(),
        group: "demo/STD".to_string(),
        email: Some("client@example.com".to_string()),
        first_name: Some("John".to_string()),
        last_name: Some("Smith".to_string()),
        leverage: Some(100),
        currency: Some("USD".to_string()),
        ..Default::default()
    }).await?;

    println!("{account:#}");
    Ok(())
}
```

## Main Modules

| Module | Purpose |
|---|---|
| `auth` | Manager connect/login and session storage |
| `accounts` | Account creation, typed account details, and batch details |
| `account_controls` | Restriction set/get/clear |
| `users` | Secure master/investor password changes |
| `finance` | Deposit, withdrawal, credit, correction, bonus |
| `groups` | List, get, create, update, delete trading groups |
| `symbols` | Symbol lists, group symbols, symbol details |
| `market_data` | Last tick, candles, tick history |
| `trading` | Typed position/opened-order/batch reads; unsafe mutations are blocked |
| `reports` | Deal history and daily reports |
| `raw` | Low-level fallback for endpoints not yet wrapped |
| `nats` (optional feature) | Backend-only, account-scoped Core NATS position signals |
| `websocket-v1` (optional feature) | Experimental cookie-authenticated, scoped RTX5 WebSocket v1 client |

## Integration Docs

- [Broker CRM integration guide](docs/CRM_INTEGRATION.md)
- [Full implementation plan](docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md)
- [Security guide](docs/SECURITY.md)
- [API coverage](docs/API_COVERAGE.md)
- [WebSocket real-time status and future AUJ flow](WEBSOCKET_REALTIME_GUIDE.md)
- [Required RTX5 WebSocket server contract](WEBSOCKET_SERVER_CHANGE_SPEC.md)
- [WebSocket v1 schemas and fixtures](contracts/websocket/v1/README.md)

## Runtime Flow

```text
Broker CRM backend
  -> RTX5 Manager SDK
    -> POST /Connect with RTX5 manager credentials (password in body, never in the URL)
      -> manager token/session
        -> broker-scoped manager APIs (Authorization: Bearer)
```

`connect()` uses secure body-based `POST /Connect`; legacy `GET /Connect`
(password in the query string) is available only through the deprecated
`connect_manager_legacy` when the `insecure-legacy-connect` feature is enabled.
The CRM frontend must never receive the manager
password. Store credentials only in the CRM backend or a secret manager.

## Example Commands

```powershell
Copy-Item .env.example .env
# Use an https endpoint. Plaintext http is rejected unless the host is loopback
# or you explicitly call .allow_insecure_http(true) (LAN/VPN testing only).
$env:RTX5_BASE_URL="https://broker.example.com"
$env:RTX5_BROKER_ID="gta_broker"
$env:RTX5_MANAGER_LOGIN="9001"
$env:RTX5_MANAGER_PASSWORD="your-manager-password"
$env:RTX5_SERVER="broker.example.com:443"
$env:RTX5_TRADER_PASSWORD="<generated-strong-password>"
cargo run --example connect
cargo run --example create_account
```

## Real-time position signals (optional Core NATS)

For a complete backend integration walkthrough, see
[NATS_REALTIME_POSITIONS_GUIDE.md](NATS_REALTIME_POSITIONS_GUIDE.md).

Enable `features = ["nats"]` to subscribe from the CRM/AUJ backend to exactly
`rtx5.positions.<positive-login>`. NATS authentication is a separate service
identity from the RTX5 manager session. TLS (`tls://`) is required by default;
plaintext is available only through an explicit loopback opt-in for local tests.

This alternative carries position signals only. It does not provide deal,
account, or tick streams and does not implement or unblock the future secure
four-stream `/manager/ws/v1` contract.

```powershell
cargo run --example nats_positions --features nats
```

The safe consumer sequence is: establish the account subscription, fetch the
authoritative account snapshot with `trading().positions(login)`, then apply
live events idempotently. Every `ReconcileRequired` item triggers another
account snapshot. Do not put `positions_all()` on a timer: it remains a
manager-wide manual compatibility snapshot, not a live transport.

This is a Core NATS subscription, even when the server has JetStream enabled or
a matching stream. It is ephemeral and can lose events during disconnects,
process failure, or backpressure. It supplies no SDK sequence, resume cursor,
replay, deduplication, total-order, or gap-free guarantee. Current publishers
also mix best-effort Core events and a JetStream-backed trade outbox on the same
subject family, so durability cannot be inferred from the subject name. Payloads
are preserved as heterogeneous JSON and any payload account identity must match
the exact subscribed login.

NATS URL and credentials stay in the backend. Browser/mobile clients continue
to consume the backend's own authenticated WebSocket or SSE contract.

## Live market-data feed (optional `feed`)

Enable `features = ["feed"]` to stream quotes and candles from the bridge's
`/ws/feed` endpoint -- the same endpoint and wire format the C++ SDK's
`LiveMarketDataApi` uses.

```powershell
cargo run --example live_feed --features feed
```

```rust
let feed = client
    .live_market_data()
    .symbols(["EURUSD", "XAUUSD"])
    .connect()
    .await?;

feed.subscribe_candles(["EURUSD"], "1m").await?;
while let Some(message) = feed.recv().await? {
    // FeedMessage::Json(..) | FeedMessage::Text(..)
}
```

The bridge is a **separate origin with a separate credential**. Configure it
with `market_data_base_url` and `broker_feed_token`; the manager session is
never sent to the feed and the feed token is never sent to the manager. The
token travels only as the `X-Broker-Token` header. Unlike the C++ SDK, this
client has no query-token mode: URL credentials leak through proxies, access
logs, telemetry, traces, and errors.

This feed is **not** the `/manager/ws/v1` reconcile protocol and does not
unblock it:

| | `feed` | `websocket-v1` |
|---|---|---|
| service | bridge / market-data | manager backend |
| credential | `X-Broker-Token` header | `__Host-rtx5_manager_access` cookie |
| scope | quotes and candles | positions, deals, account, ticks |
| ordering | none | per-scope delivery sequence |
| recovery | reconnect and resubscribe | explicit REST reconciliation |

Because the feed carries no delivery sequence, no snapshot/delta marking, and
no replay, never derive position, P&L, or account state from it. Treat every
message as the latest observed quote. Authoritative state comes from REST or,
once deployed, from `websocket-v1`.

## Gateway `/ws/v2` stream (optional `gateway-ws`)

Enable `features = ["gateway-ws"]` to stream account state and market data from
the gateway. See [GATEWAY_WS_V2_IMPLEMENTATION.md](GATEWAY_WS_V2_IMPLEMENTATION.md)
for the full protocol, deployment notes, and reconciliation rules.

```powershell
cargo run --example gateway_stream --features gateway-ws
```

```rust
let stream = client.gateway_stream().connect().await?;
stream.subscribe(&GatewayChannel::Positions(10019)).await?;
stream.subscribe(&GatewayChannel::Ticks("EURUSD".into())).await?;

while let Some(message) = stream.recv().await? {
    match message {
        GatewayMessage::Data { channel, data } => { /* .. */ }
        GatewayMessage::Error { channel, message } => { /* rejected */ }
        _ => {}
    }
}
```

Channels are a typed enum, so an unroutable channel cannot be built:
`Positions(login)`, `Account(login)`, `Metrics(login)`, `Ticks(symbol)`, and
`Candles(symbol, timeframe)`. `orders`, `deals`, and `depth` are deliberately
absent -- the gateway parses them and answers
`Channel unavailable: live subscription is not supported`.

Account channels require `gateway_bearer_token`; the server derives broker and
role scope from the JWT claims. **Connecting without a token succeeds** and
silently yields public channels only, so the SDK refuses account subscriptions
locally rather than letting that pass unnoticed. The token is sent only as
`Authorization: Bearer`; the gateway also accepts `?token=`, which this client
never uses.

Like the feed, this stream has no delivery sequence, no snapshot/delta marking,
and no replay. Reconcile against REST after every reconnect and make no
gap-free claim.

## Transport hardening in 0.2.0

- Classified safe reads retry connect failures, timeouts, and HTTP `429`, `502`, `503`, and `504`. The default `RetryPolicy` allows two retries with a 100 ms exponential base delay and a 30 s ceiling. Set `max_retries` to `0` to disable them. Mutations, authentication, disconnect, and `RawApi` calls are never automatically retried.
- A safe read that receives `401` performs one single-flight `POST /api/v1/manager/auth/refresh`, atomically rotates the access/refresh pair, then replays the read once. `auth().refresh()` exposes the same operation explicitly. An unusable or rejected refresh clears the stale session; manager credentials are not silently replayed.
- Every response body is streamed through an 8 MiB default limit, configurable with `Rtx5ClientBuilder::max_response_bytes`. Oversized and invalid UTF-8 responses return dedicated errors.
- Request paths are appended below the configured base URL path. For example, base `https://host/manager/api` plus `/Accounts` becomes `https://host/manager/api/Accounts`. Absolute paths that could escape the prefix, dot segments, query/fragment text, and backslashes are rejected.
- `Debug` output redacts manager/trader passwords, session material, and API response bodies. SDK-owned manager/session secrets use best-effort zeroization. Callers can invoke `zeroize::Zeroize` on public secret-bearing requests and `Session`; this is memory hygiene, not a guarantee that all allocator, serializer, HTTP, or cloned copies are erased.

```rust
use rtx5_sdk::{RetryPolicy, Rtx5Client};
use std::time::Duration;

fn main() -> rtx5_sdk::Result<()> {
    let _client = Rtx5Client::builder()
        .base_url("https://broker.example.com/manager/api")
        .retry_policy(RetryPolicy {
            max_retries: 2,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(30),
        })
        .max_response_bytes(8 * 1024 * 1024)
        .build()?;

    Ok(())
}
```

## Exact decimal requests

Existing `f64` request types and methods remain available as compatibility conveniences and retain their bounded eight-decimal formatting. For values that must preserve an exact base-10 wire representation, parse `DecimalValue` from a string and use the parallel exact request DTOs and `_exact` methods.

```rust
use rtx5_sdk::{DecimalValue, Rtx5Client};

#[tokio::main]
async fn main() -> rtx5_sdk::Result<()> {
    let client = Rtx5Client::builder()
        .base_url(std::env::var("RTX5_BASE_URL").expect("RTX5_BASE_URL is required"))
        .broker_id(std::env::var("RTX5_BROKER_ID").expect("RTX5_BROKER_ID is required"))
        .manager_login(std::env::var("RTX5_MANAGER_LOGIN").expect("RTX5_MANAGER_LOGIN is required"))
        .manager_password(std::env::var("RTX5_MANAGER_PASSWORD").expect("RTX5_MANAGER_PASSWORD is required"))
        .server(std::env::var("RTX5_SERVER").expect("RTX5_SERVER is required"))
        .build()?;

    client.connect().await?;
    let result = client.finance().deposit_exact_with_idempotency_key(
        10001,
        "0.30000000000000004".parse::<DecimalValue>()?,
        Some("approved funding".into()),
        Some("crm-deposit-10001-0001".into()),
    ).await?;
    println!("idempotency={:?}", result.idempotency_status);

    Ok(())
}
```

Exact request variants remain available for source compatibility. Account
creation uses secure POST but has no server idempotency claim. Secure finance
supports exact deposit, balance adjustment, withdrawal, and transfer operations;
reuse a stable key only for an identical logical operation and payload.
Create-and-deposit and order send/close/modify currently return
`UnsupportedSecureTransport` without network I/O because no secure manager POST
contract was verified for them.

## Current boundaries

- Login uses secure `POST /Connect`; deprecated, feature-gated `connect_manager_legacy` retains `GET /Connect` only for unmigrated backends.
- Session authentication uses `Authorization: Bearer`; the deprecated `?id=<token>` query transport is not attached.
- Account creation is `POST /AccountCreate`, is never automatically replayed, and carries no server idempotency claim. Finance POST routes carry the same stable key in the JSON body and header and may replay only with the identical key/payload. This is not a universal idempotency guarantee.
- Typed reads include account details, positions, opened orders, deals, last ticks, candles, and daily reports. Batch account, position, and deal reads are implemented. Unverified response surfaces remain `serde_json::Value`.
- Account restriction set/get/clear and secure master/investor password change are implemented. Account disable or halt/resume is not advertised because no independent read-back contract was verified.
- The legacy query-token WebSocket tick/position/deal/account routes remain
  `blocked-contract`. The feature-gated `websocket-v1` runtime implements the
  proposed secure `/manager/ws/v1` client contract (cookie-only auth, strict
  HTTPS/WSS and Origin validation, scoped subscriptions, bounded queues,
  reconnect plus mandatory reconciliation). It is off by default and remains
  **experimental / blocked-live** until an Achiever server deployment passes
  credentialed canary verification. It is not proof that a compatible server
  exists. The optional backend-only Core NATS position
  signal is separate and deliberately uses REST snapshots for
  bootstrap/recovery; it has no gap-free or reconnect-authority guarantee.
- `DecimalValue` preserves the lexical decimal delivered to the SDK, but cannot recover precision already lost through upstream Go `float64` serialization.
- This release does not establish AUJ integration, every-tick recovery, live broker compatibility, or production readiness. Those require the consuming application, authoritative contracts, credentials, and live verification outside this repository.

The detailed implemented/blocked matrix is in
[API coverage](docs/API_COVERAGE.md). `RawApi` remains an explicit, non-retried
escape hatch for caller-owned contracts.
