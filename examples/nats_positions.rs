#[cfg(not(feature = "nats"))]
fn main() {
    eprintln!("run with: cargo run --example nats_positions --features nats");
}

#[cfg(feature = "nats")]
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rtx5_sdk::{NatsAuth, NatsPositionClient, NatsSecret, PositionStreamItem, Rtx5Client};

    // Both clients belong in the CRM/AUJ backend. Never send either credential
    // set or the NATS URL to a browser/mobile client.
    let http = Rtx5Client::builder()
        .base_url(required("RTX5_BASE_URL")?)
        .broker_id(required("RTX5_BROKER_ID")?)
        .manager_login(required("RTX5_MANAGER_LOGIN")?)
        .manager_password(required("RTX5_MANAGER_PASSWORD")?)
        .server(required("RTX5_SERVER")?)
        .build()?;
    http.connect().await?;

    let nats = NatsPositionClient::builder()
        .server(required("RTX5_NATS_URL")?)
        .auth(NatsAuth::UserPassword {
            username: required("RTX5_NATS_USER")?,
            password: NatsSecret::new(required("RTX5_NATS_PASSWORD")?)?,
        })
        .connect()
        .await?;

    let login = required("RTX5_ACCOUNT_LOGIN")?.parse::<i64>()?;
    let mut updates = nats.subscribe_positions(login).await?;
    while let Some(item) = updates.recv().await {
        match item {
            PositionStreamItem::ReconcileRequired(reason) => {
                let authoritative = http.trading().positions(login).await?;
                // Atomically replace/reconcile local account state. Do not start
                // a timer poll: Core NATS supplies live signals between snapshots.
                println!("reconcile={reason:?} positions={}", authoritative.len());
            }
            PositionStreamItem::Event(event) => {
                // Idempotently update backend state, then fan out through the
                // backend's authenticated WebSocket/SSE endpoint.
                println!("position event type={:?}", event.event_type);
            }
            PositionStreamItem::Connection(state) => println!("nats={state:?}"),
            PositionStreamItem::InvalidPayload { reason, .. } => {
                eprintln!("invalid NATS position payload: {reason}")
            }
            PositionStreamItem::TransportError { message } => {
                eprintln!("NATS position transport: {message}")
            }
        }
    }
    Ok(())
}

#[cfg(feature = "nats")]
fn required(key: &'static str) -> Result<String, Box<dyn std::error::Error>> {
    std::env::var(key).map_err(move |_| format!("{key} is required").into())
}
