# RTX5 Broker CRM Integration Plan

## Objective

Build a broker-facing SDK that lets broker CRM backends connect to RTX5 with broker-scoped manager credentials and perform account, group, symbol, market-data, trading, finance, and reporting operations.

The SDK is the broker-facing contract. Broker CRM developers should not need to understand internal RTX5 backend services or raw manager endpoint details.

## High-Level Flow

```text
Broker CRM frontend
  -> Broker CRM backend
    -> RTX5 Rust SDK
      -> RTX5 broker backend
        -> RTX5 manager session
          -> account, group, symbol, market data, trade, finance, report APIs
```

The frontend must call only the broker CRM backend. Manager credentials and manager session tokens stay server-side.

## Broker Onboarding Package

Each broker should receive:

| Item | Purpose |
|---|---|
| SDK GitHub URL | Source for the Rust SDK package |
| Release tag or commit SHA | Locks the broker CRM to a tested SDK version |
| RTX5 base URL | Broker backend endpoint |
| Broker ID | Tenant identifier, for example `gta_broker` |
| Server address | Registered broker server address |
| Manager login | Scoped manager account for CRM integration |
| Manager password | Secret for SDK connection |
| Default group | Default account group for new account requests |
| Postman collection | Manual endpoint testing |
| Integration guide | CRM backend implementation steps |
| Security guide | Credential and audit rules |

## CRM Admin UI

Add an RTX5 integration settings page in the broker CRM admin panel.

Only broker admins should access this page.

Required fields:

| Field | Example |
|---|---|
| RTX5 base URL | `https://broker-api.example.com` |
| Broker ID | `gta_broker` |
| Server | `broker.example.com:443` |
| Manager login | `9001` |
| Manager password | Stored encrypted |
| Default group | `demo/STD` |
| Default currency | `USD` |
| Default leverage | `100` |
| Account approval mode | Manual or automatic |

Required actions:

- Test connection.
- Save settings.
- Rotate manager password.
- Load groups from RTX5.
- Load symbols for a selected group.
- Enable or disable account-request approval.
- View last connection status and last error.

## Credential Flow

```text
1. Broker admin enters RTX5 settings in CRM admin UI.
2. CRM backend encrypts and stores manager credentials.
3. CRM backend creates an SDK client from stored settings.
4. SDK calls RTX5 manager connect.
5. RTX5 validates manager login, password, server, broker scope, and permissions.
6. RTX5 returns a manager session token.
7. SDK stores the token in memory.
8. SDK uses the token for account, group, symbol, market, trading, finance, and report calls.
```

Credential rules:

- Never send manager credentials to the browser after saving.
- Never expose manager session tokens to the browser.
- Store credentials encrypted at rest.
- Use TLS for all SDK traffic.
- Use one manager credential per CRM integration.
- Use scoped permissions for the manager credential.
- Rotate credentials when a CRM admin leaves the company.

## Rust SDK Setup

Add the SDK to the broker CRM backend:

```toml
[dependencies]
rtx5-sdk = { git = "https://github.com/rtx5-orrnn/rtx5-sdk.git", branch = "main" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

After an approved `v0.2.0` release tag has been created, production consumers can pin it:

```toml
rtx5-sdk = { git = "https://github.com/rtx5-orrnn/rtx5-sdk.git", tag = "v0.2.0" }
```

Until that tag exists, pin an approved exact commit rather than assuming that
the package version means a release was published.

Environment variables:

```text
RTX5_BASE_URL=https://broker-api.example.com
RTX5_BROKER_ID=gta_broker
RTX5_MANAGER_LOGIN=9001
RTX5_MANAGER_PASSWORD=********
RTX5_SERVER=broker.example.com:443
RTX5_DEFAULT_GROUP=demo/STD
RTX5_DEFAULT_CURRENCY=USD
RTX5_DEFAULT_LEVERAGE=100
```

## SDK Client Initialization

```rust
use rtx5_sdk::Rtx5Client;

pub fn build_rtx5_client() -> rtx5_sdk::Result<Rtx5Client> {
    Rtx5Client::builder()
        .base_url(std::env::var("RTX5_BASE_URL").unwrap())
        .broker_id(std::env::var("RTX5_BROKER_ID").unwrap())
        .manager_login(std::env::var("RTX5_MANAGER_LOGIN").unwrap())
        .manager_password(std::env::var("RTX5_MANAGER_PASSWORD").unwrap())
        .server(std::env::var("RTX5_SERVER").unwrap())
        .build()
}
```

## Account Request Flow

Recommended flow:

```text
1. CRM user requests a new trading account.
2. CRM stores request as pending.
3. Broker admin reviews KYC/risk/profile data.
4. Broker admin approves the request.
5. CRM backend connects to RTX5 through SDK.
6. CRM backend calls account creation.
7. RTX5 creates the trading account under the manager broker scope.
8. CRM stores returned trading login.
9. CRM notifies the user.
```

Example:

```rust
use rtx5_sdk::{CreateAccountRequest, Rtx5Client};

pub async fn approve_account_request(
    client: &Rtx5Client,
    email: String,
    first_name: String,
    last_name: String,
) -> rtx5_sdk::Result<serde_json::Value> {
    client.connect().await?;

    client.accounts().create_trading_account(CreateAccountRequest {
        master_password: generate_trader_password(),
        group: std::env::var("RTX5_DEFAULT_GROUP").unwrap(),
        first_name: Some(first_name),
        last_name: Some(last_name),
        email: Some(email),
        leverage: Some(100),
        currency: Some("USD".to_string()),
        ..Default::default()
    }).await
}

fn generate_trader_password() -> String {
    "ReplaceWithStrongGeneratedPassword123".to_string()
}
```

## Groups And Symbols

CRM should load groups from RTX5 instead of hardcoding them.

```rust
let groups = client.groups().list().await?;
let symbols = client.symbols().list_for_group("demo/STD").await?;
```

Use this for:

- Account creation group dropdown.
- Trading permissions preview.
- Symbol picker.
- CRM-side display of spread, commission, swap, and visibility settings.

## Market Data

CRM can use SDK market-data helpers for admin panels, dashboards, and lightweight quote previews.

```rust
let tick = client.market_data().last_tick(["EURUSD", "XAUUSD"]).await?;
```

The Rust SDK does not implement a confirmed RTX5 streaming contract. Trading
terminals and high-frequency quote screens need a separately verified
CRM/backend streaming source; do not infer one from this polling helper.

## Finance

Finance operations must require broker-admin approval and audit logging.

```rust
let deposit = client
    .finance()
    .deposit(200009, 1000.0, Some("CRM approved deposit".to_string()))
    .await?;

let withdrawal = client
    .finance()
    .withdraw(200009, 250.0, Some("CRM approved withdrawal".to_string()))
    .await?;
```

Recommended CRM tables:

```text
crm_deposit_requests
crm_withdrawal_requests
crm_finance_audit_logs
crm_rtx5_sync_logs
```

## Trading

CRM trading operations should be disabled by default unless the broker explicitly enables dealer/admin trading from CRM.

Example:

```rust
use rtx5_sdk::OrderSendRequest;

let order = client.trading().send_order(OrderSendRequest {
    login: 200009,
    symbol: "EURUSD".to_string(),
    operation: "BUY".to_string(),
    lots: 0.10,
    price: None,
    stop_loss: Some(0.0),
    take_profit: Some(0.0),
}).await?;
```

Required controls:

- Manager permission check.
- Broker setting to enable CRM trading.
- Per-admin permission.
- Full audit trail.
- Optional maker/checker approval for high-risk actions.

## Reports

CRM can pull deal history and daily account reports:

```rust
use rtx5_sdk::LoginTimeRangeRequest;

let deals = client.reports().deal_history(LoginTimeRangeRequest {
    login: 200009,
    from: "2026-06-01T00:00:00Z".to_string(),
    to: "2026-06-02T00:00:00Z".to_string(),
}).await?;
```

Use report sync jobs for heavy reporting instead of loading large reports on every page view.

## CRM Backend Endpoints

Recommended broker CRM backend API:

```http
POST /crm/rtx5/test-connection
POST /crm/rtx5/settings
GET  /crm/rtx5/groups
GET  /crm/rtx5/symbols?group=demo/STD

POST /crm/accounts/request
GET  /crm/accounts/requests
POST /crm/accounts/requests/{id}/approve
POST /crm/accounts/requests/{id}/reject

POST /crm/accounts/{login}/deposit
POST /crm/accounts/{login}/withdraw
GET  /crm/accounts/{login}/deals
GET  /crm/accounts/{login}/daily
```

## Audit Requirements

Every SDK-triggered action should record:

| Field | Purpose |
|---|---|
| request ID | Trace a CRM request end to end |
| broker ID | Tenant scope |
| CRM admin ID | Who initiated the action |
| manager login | Which RTX5 manager credential was used |
| action | Account, finance, trade, group, symbol, report |
| target login | Trading account affected |
| request payload hash | Tamper-evident reference |
| response status | Success or failure |
| error code/message | Failure reason |
| IP address | Admin/request source |
| timestamp | Audit ordering |

Do not store raw passwords, full session tokens, or payment card details in audit logs.

## Error Handling

CRM should map SDK errors to clear admin messages:

| Error case | CRM message |
|---|---|
| Invalid manager credential | RTX5 connection failed. Check manager login/password. |
| Invalid server | RTX5 server is not registered for this broker. |
| Missing permission | Manager credential does not have required permission. |
| Invalid group | Selected group is not available. |
| Duplicate email/login | Account already exists or cannot be created. |
| Market closed | Trading action cannot be completed now. |
| Rate limited | Retry after cooldown. |

## Testing Checklist

Before production:

- Test connection succeeds from CRM backend.
- Wrong password fails cleanly.
- Group list loads.
- Symbol list loads for default group.
- Demo account creation works.
- Created account is linked to the correct broker.
- Deposit approval creates RTX5 balance entry.
- Withdrawal approval creates RTX5 balance entry.
- Deal history loads for created account.
- CRM audit logs contain all required fields.
- Manager password is encrypted in storage.
- Manager password is not returned by any CRM API.
- Frontend never receives manager session token.
- SDK version is pinned to a release tag or commit.

## Production Rollout

1. Create a dedicated RTX5 manager credential for the broker CRM.
2. Assign minimum required permissions.
3. Add broker server entry in RTX5.
4. Configure CRM settings.
5. Run connection test.
6. Run account creation test on demo group.
7. Run finance test with a small demo amount.
8. Verify reports.
9. Enable production account requests.
10. Monitor SDK errors and audit logs for the first live day.

## Versioning

Use semantic versioning:

```text
v0.1.x - historical first integration and compatibility work
v0.2.x - transport hardening and exact-decimal request support; responses remain opaque
future (uncommitted) - typed response models only after authoritative schemas or fixtures exist
v1.0.0 - stable broker-facing SDK contract after contract and live validation
```

Broker CRM production deployments should pin a release tag.
