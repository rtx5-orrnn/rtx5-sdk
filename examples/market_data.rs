use rtx5_sdk::{Rtx5Client, TimeRangeRequest};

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

    let tick = client.market_data().last_tick(["EURUSD", "XAUUSD"]).await?;
    println!("last_tick={tick:#?}");

    let candles = client
        .market_data()
        .candles(
            "EURUSD",
            TimeRangeRequest {
                from: "2026-06-01T00:00:00Z".to_string(),
                to: "2026-06-02T00:00:00Z".to_string(),
            },
        )
        .await?;
    println!("candles={candles:#?}");

    Ok(())
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is required"))
}
