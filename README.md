# RTX5 Manager SDK

Rust SDK for broker CRM integrations with RTX5.

RTX5 is the trading backend. The SDK follows the familiar broker-manager connection model: the CRM backend stores manager credentials, establishes a broker-scoped manager session, then calls account, group, symbol, market-data, trading, finance, and reporting APIs.

## Install

```toml
[dependencies]
rtx5-sdk = { git = "https://github.com/rtx5-orrnn/rtx5-sdk.git", tag = "v0.1.0" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

For private broker delivery, pin the exact commit or release tag.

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

## Notes

- SDK v1 wraps the existing RTX5 manager-style endpoints such as `/AccountCreate`, `/GroupList`, `/SymbolList`, `/TickLast`, `/OrderSend`, `/Deposit`, and `/DealHistory`. Login defaults to `POST /api/v2/auth/login`; the legacy `GET /Connect` remains available via the deprecated `connect_manager_legacy`.
- Authentication is sent as `Authorization: Bearer`; the deprecated `?id=<token>` query transport is no longer attached. State-changing calls (account creation, deposits/withdrawals, order entry) send an `Idempotency-Key` header.
- Return payloads are currently `serde_json::Value` because RTX5 manager endpoints return mixed legacy and JSON shapes.
- The SDK is the stable broker-facing interface; backend endpoint shapes can be cleaned later without forcing CRM code changes.
