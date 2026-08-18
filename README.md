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
| `accounts` | Account creation, list, and account details |
| `finance` | Deposit, withdrawal, credit, correction, bonus |
| `groups` | List, get, create, update, delete trading groups |
| `symbols` | Symbol lists, group symbols, symbol details |
| `market_data` | Last tick, candles, tick history |
| `trading` | Send, close, modify orders; read positions/orders |
| `reports` | Deal history and daily reports |
| `raw` | Low-level fallback for endpoints not yet wrapped |

## Integration Docs

- [Broker CRM integration guide](docs/CRM_INTEGRATION.md)
- [Full implementation plan](docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md)
- [Security guide](docs/SECURITY.md)
- [API coverage](docs/API_COVERAGE.md)

## Runtime Flow

```text
Broker CRM backend
  -> RTX5 Manager SDK
    -> POST /api/v2/auth/login with RTX5 manager credentials (password in body, never in the URL)
      -> manager token/session
        -> broker-scoped manager APIs (Authorization: Bearer)
```

`connect()` defaults to the secure body-based login; the legacy `GET /Connect`
transport (password in the query string) is available only via the deprecated
`connect_manager_legacy`. The CRM frontend must never receive the manager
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

## Transport hardening in 0.2.0

- Classified safe reads retry connect failures, timeouts, and HTTP `429`, `502`, `503`, and `504`. The default `RetryPolicy` allows two retries with a 100 ms exponential base delay and a 30 s ceiling. Set `max_retries` to `0` to disable them. Mutations, authentication, disconnect, and `RawApi` calls are never automatically retried.
- A safe read that receives `401` performs at most one coordinated re-login through `POST /api/v2/auth/login`, then replays the read once. This is reauthentication, not a refresh-token HTTP flow; the SDK has no confirmed refresh endpoint.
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
use rtx5_sdk::{DecimalValue, OrderSendExactRequest, Rtx5Client};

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
    client.trading().send_order_exact(OrderSendExactRequest {
        login: 10001,
        symbol: "EURUSD".into(),
        operation: "buy".into(),
        lots: "0.30000000000000004".parse::<DecimalValue>()?,
        price: None,
        stop_loss: None,
        take_profit: None,
    }).await?;

    Ok(())
}
```

Exact variants exist for account creation/create-and-deposit, order send/close/modify, deposit, balance adjustment, and withdrawal. Their keyed mutation variants use the corresponding `_exact_with_idempotency_key` names.

## Current boundaries

- Login defaults to secure `POST /api/v2/auth/login`; deprecated `connect_manager_legacy` still exposes the legacy `GET /Connect` transport for unmigrated backends.
- Session authentication uses `Authorization: Bearer`; the deprecated `?id=<token>` query transport is not attached.
- Account creation/create-and-deposit, order send/close/modify, deposit/balance-adjustment/withdrawal, and group create/update POST methods attach an `Idempotency-Key`; keyed account, trading, and finance variants let callers supply a stable value. Disconnect and group delete do not attach this header. This SDK does not prove or guarantee that an RTX5 server enforces de-duplication.
- Responses remain opaque `serde_json::Value`; authoritative typed response DTOs are deferred until schemas or fixtures are supplied.
- WebSocket streaming, password-change/disable/resume wrappers, and other unconfirmed lifecycle endpoints are not implemented. `RawApi` remains an explicit, non-retried escape hatch.
- This release does not establish AUJ integration, every-tick recovery, live broker compatibility, or production readiness. Those require the consuming application, authoritative contracts, credentials, and live verification outside this repository.
