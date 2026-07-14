# Broker CRM Integration Guide

## Goal

Allow a broker CRM backend to create and manage RTX5 trading accounts using RTX5 manager credentials.

The CRM frontend talks only to the CRM backend. The CRM backend calls this SDK.

```text
CRM frontend
  -> CRM backend
    -> rtx5-sdk
      -> RTX5 broker backend
```

## Required Broker Settings

Store these values on the CRM backend:

| Setting | Example | Notes |
|---|---|---|
| `RTX5_BASE_URL` | `https://broker-api.example.com` | Broker backend URL |
| `RTX5_BROKER_ID` | `gta_broker` | Broker tenant ID |
| `RTX5_MANAGER_LOGIN` | `9001` | Manager login issued for CRM integration |
| `RTX5_MANAGER_PASSWORD` | secret | Store encrypted |
| `RTX5_SERVER` | `broker.example.com:443` | Broker server address registered in RTX5 |
| `RTX5_DEFAULT_GROUP` | `demo/STD` | Default group for account requests |

## Recommended CRM Flow

1. User submits an account request in the broker CRM.
2. CRM stores the request as `pending`.
3. Broker admin approves the request.
4. CRM backend calls `client.connect().await?`.
5. CRM backend calls `client.accounts().create_trading_account(...)`.
6. CRM stores the returned RTX5 account login.
7. CRM notifies the user.

## Example Approval Handler

```rust
use rtx5_sdk::{CreateAccountRequest, Rtx5Client};

pub async fn approve_account_request(client: &Rtx5Client, email: String) -> rtx5_sdk::Result<i64> {
    client.connect().await?;

    let response = client.accounts().create_trading_account(CreateAccountRequest {
        master_password: generate_trader_password(),
        group: "demo/STD".to_string(),
        email: Some(email),
        leverage: Some(100),
        currency: Some("USD".to_string()),
        ..Default::default()
    }).await?;

    let login = response
        .get("login")
        .or_else(|| response.get("account_login"))
        .and_then(|v| v.as_i64())
        .unwrap_or_default();

    Ok(login)
}

/// Generate a strong, unique trader password with a CSPRNG.
///
/// Do NOT return a hardcoded literal — every account must get its own
/// unpredictable password. Example using the `rand` crate:
fn generate_trader_password() -> String {
    use rand::Rng;
    const CHARSET: &[u8] =
        b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789!@#$%^&*";
    let mut rng = rand::thread_rng();
    (0..20)
        .map(|_| CHARSET[rng.gen_range(0..CHARSET.len())] as char)
        .collect()
}
```

## Admin UI Requirements

Only broker admins should access the RTX5 integration settings page.

Required UI actions:

- Test connection.
- Save credentials.
- Select default group.
- Select default currency/leverage.
- Enable or disable account-request approval.
- View SDK/API health.

Never display the saved manager password after storing it.

## Backend API Shape for CRM

Recommended CRM backend endpoints:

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

These are CRM-owned endpoints. They should call the SDK internally.
