use rtx5_sdk::Rtx5Client;

#[tokio::main]
async fn main() -> rtx5_sdk::Result<()> {
    let login: i64 = env("RTX5_TEST_LOGIN")
        .parse()
        .expect("RTX5_TEST_LOGIN must be an integer");

    let client = Rtx5Client::builder()
        .base_url(env("RTX5_BASE_URL"))
        .broker_id(env("RTX5_BROKER_ID"))
        .manager_login(env("RTX5_MANAGER_LOGIN"))
        .manager_password(env("RTX5_MANAGER_PASSWORD"))
        .server(env("RTX5_SERVER"))
        .build()?;

    client.connect().await?;

    let response = client
        .finance()
        .deposit(login, 100.0, Some("sdk test deposit".to_string()))
        .await?;

    println!("{response:#}");
    Ok(())
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is required"))
}
