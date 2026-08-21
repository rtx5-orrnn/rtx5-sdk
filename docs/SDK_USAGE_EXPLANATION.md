# RTX5 SDK Usage Explanation

## What This Is

`rtx5-sdk` is a Rust library crate for broker CRM backends that need to talk to RTX5 manager APIs. It is not a standalone service. The intended flow is:

`CRM frontend -> CRM backend -> rtx5-sdk -> RTX5 broker backend`

The frontend should never handle RTX5 manager credentials or session tokens. The CRM backend owns the credentials, builds the client, connects, and then calls the SDK modules it needs.

## What It Is Used For

The SDK is used to perform broker-manager operations from backend code, including:

- manager login and session handling
- trading account creation
- group lookup and group management
- symbol lookup
- market data reads
- trading actions
- finance actions
- reports and history reads

## Main Entry Point

The main type is `Rtx5Client`.

Typical backend flow:

1. Build the client with RTX5 connection settings.
2. Call `client.connect().await?`.
3. Use module helpers like `accounts()`, `groups()`, `symbols()`, `market_data()`, `trading()`, `finance()`, and `reports()`.

Example:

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
        master_password: std::env::var("RTX5_TRADER_PASSWORD").unwrap(),
        group: "demo/STD".to_string(),
        email: Some("client@example.com".to_string()),
        leverage: Some(100),
        currency: Some("USD".to_string()),
        ..Default::default()
    }).await?;

    println!("{account:#}");
    Ok(())
}
```

## Required Configuration

The CRM backend typically keeps these values server-side:

```env
RTX5_BASE_URL=https://broker-backend.example.com
RTX5_BROKER_ID=gta_broker
RTX5_MANAGER_LOGIN=9001
RTX5_MANAGER_PASSWORD=change-me
RTX5_SERVER=broker.example.com:443
RTX5_DEFAULT_GROUP=demo/STD
RTX5_DEFAULT_CURRENCY=USD
RTX5_DEFAULT_LEVERAGE=100
```

Example-only values:

```env
RTX5_TRADER_PASSWORD=<generated-strong-password>
RTX5_TEST_EMAIL=sdk-client@example.com
RTX5_TEST_LOGIN=123456
```

## How It Connects

The default login path is secure `POST /Connect` with credentials in the JSON
body. Explicit and `401`-recovery refresh uses
`POST /api/v1/manager/auth/refresh`.

After login, the SDK stores the manager session in memory and sends only its
access token as `Authorization: Bearer` on session-backed requests. Deprecated
`GET /Connect` exists only with the `insecure-legacy-connect` feature.

## Main Modules

- `auth` - manager login and session handling
- `accounts` - secure account creation, list, typed single/batch details
- `account_controls` - restriction set/get/clear
- `users` - secure master/investor password changes
- `groups` - group list, read, create, update, delete
- `symbols` - symbol list and symbol details
- `market_data` - last tick, candles, tick history
- `trading` - typed position/opened-order/batch reads; manager mutations blocked pending secure POST contracts
- `finance` - secure idempotent deposit, withdraw, balance adjustment, transfer
- `reports` - deal history and daily reports
- `raw` - low-level fallback for manager endpoints not wrapped yet

## Practical CRM Backend Flow

For a broker CRM backend, the usual pattern is:

1. Admin enters RTX5 settings in a server-side settings page.
2. Backend stores the manager password securely.
3. Backend creates an `Rtx5Client`.
4. Backend connects to RTX5.
5. Backend calls the relevant SDK module based on the action.
6. Backend returns only CRM-owned results to the frontend.

Example CRM endpoints often look like:

```http
POST /crm/rtx5/test-connection
POST /crm/rtx5/settings
GET  /crm/rtx5/groups
GET  /crm/rtx5/symbols?group=demo/STD
POST /crm/accounts/request
POST /crm/accounts/{request_id}/approve
POST /crm/accounts/{login}/deposit
POST /crm/accounts/{login}/withdraw
GET  /crm/accounts/{login}/deals
```

## Example Commands

```powershell
$env:RTX5_BASE_URL="https://broker.example.com"
$env:RTX5_BROKER_ID="gta_broker"
$env:RTX5_MANAGER_LOGIN="9001"
$env:RTX5_MANAGER_PASSWORD="your-manager-password"
$env:RTX5_SERVER="broker.example.com:443"

cargo run --example connect
```

For account creation:

```powershell
$env:RTX5_DEFAULT_GROUP="demo/STD"
$env:RTX5_TRADER_PASSWORD="<generated-strong-password>"
cargo run --example create_account
```

## Important Notes

- Core reads return typed `AccountDetails`, `Position`, `Order`, `Deal`, `Tick`,
  `Candle`, and `DailyReport` models. Restriction, mutation, permission,
  API-error, and idempotency results are typed as well. Group, symbol,
  account-list, account-create, and tick-history responses intentionally remain
  `serde_json::Value` until authoritative response contracts are established,
  so CRM code must validate those flexible surfaces itself.
- The SDK uses TLS by default.
- Manager credentials and session tokens should stay server-side.
- This crate does not implement CRM auth, RBAC, MFA, audit logging, storage, Docker, or deployment.

