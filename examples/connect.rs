use rtx5_sdk::Rtx5Client;

#[tokio::main]
async fn main() -> rtx5_sdk::Result<()> {
    let client = Rtx5Client::builder()
        .base_url(env("RTX5_BASE_URL"))
        .broker_id(env("RTX5_BROKER_ID"))
        .manager_login(env("RTX5_MANAGER_LOGIN"))
        .manager_password(env("RTX5_MANAGER_PASSWORD"))
        .server(env("RTX5_SERVER"))
        .build()?;

    let session = client.connect().await?;
    println!("connected token_len={}", session.token.len());

    let groups = client.groups().list().await?;
    println!("groups={groups:#}");

    Ok(())
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is required"))
}
