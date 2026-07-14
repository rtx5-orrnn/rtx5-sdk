use rtx5_sdk::{AccountMode, CreateAccountRequest, Rtx5Client};

#[tokio::main]
async fn main() -> rtx5_sdk::Result<()> {
    let client = Rtx5Client::builder()
        .base_url(env("RTX5_BASE_URL"))
        .broker_id(env("RTX5_BROKER_ID"))
        .manager_login(env("RTX5_MANAGER_LOGIN"))
        .manager_password(env("RTX5_MANAGER_PASSWORD"))
        .server(env("RTX5_SERVER"))
        .build()?;

    client.connect().await?;

    let account = client
        .accounts()
        .create_trading_account(CreateAccountRequest {
            // No hardcoded default: the trader master password must be supplied by
            // the operator (ideally from a real password generator/secret store).
            master_password: env("RTX5_TRADER_PASSWORD"),
            group: env("RTX5_DEFAULT_GROUP"),
            first_name: Some("SDK".to_string()),
            last_name: Some("Client".to_string()),
            email: Some(env_or("RTX5_TEST_EMAIL", "sdk-client@example.com")),
            leverage: Some(100),
            currency: Some("USD".to_string()),
            account_mode: Some(AccountMode::Hedging),
            comment: Some("created from rtx5-sdk example".to_string()),
            ..Default::default()
        })
        .await?;

    println!("{account:#}");
    Ok(())
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is required"))
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}
