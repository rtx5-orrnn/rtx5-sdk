#[cfg(not(feature = "gateway-ws"))]
fn main() {
    eprintln!("run with: cargo run --example gateway_stream --features gateway-ws");
}

#[cfg(feature = "gateway-ws")]
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rtx5_sdk::{GatewayChannel, GatewayMessage, Rtx5Client};

    // The gateway JWT belongs in the CRM/AUJ backend. The browser never
    // receives it and never connects to the gateway itself.
    let mut builder = Rtx5Client::builder()
        .base_url(required("RTX5_BASE_URL")?)
        .gateway_base_url(required("RTX5_GATEWAY_BASE_URL")?);
    // Optional: without it the stream still connects, but only public channels
    // are available.
    if let Ok(token) = std::env::var("RTX5_GATEWAY_BEARER_TOKEN") {
        builder = builder.gateway_bearer_token(token);
    }
    let client = builder.build()?;

    let stream = client.gateway_stream().connect().await?;
    println!(
        "connected to {} (authenticated={})",
        stream.endpoint(),
        stream.is_authenticated()
    );

    stream
        .subscribe(&GatewayChannel::Ticks("EURUSD".into()))
        .await?;
    stream
        .subscribe(&GatewayChannel::Candles("EURUSD".into(), "1m".into()))
        .await?;

    // Account channels need a JWT; the SDK refuses them locally without one.
    if stream.is_authenticated() {
        if let Ok(login) = required("RTX5_ACCOUNT_LOGIN")?.parse::<i64>() {
            stream.subscribe(&GatewayChannel::Positions(login)).await?;
            stream.subscribe(&GatewayChannel::Account(login)).await?;
        }
    }

    // There is no delivery sequence and no replay here: after any reconnect,
    // reconcile against REST before trusting later events.
    let mut seen = 0u32;
    while let Some(message) = stream.recv().await? {
        match message {
            GatewayMessage::Data { channel, data } => println!("{channel}: {data}"),
            GatewayMessage::Subscribed { channel } => println!("subscribed: {channel}"),
            GatewayMessage::Capabilities(value) => println!("capabilities: {value}"),
            GatewayMessage::Error { channel, message } => {
                eprintln!("rejected {channel}: {message}")
            }
            GatewayMessage::Other(value) => println!("unrecognized frame: {value}"),
        }
        seen += 1;
        if seen == 20 {
            break;
        }
    }

    stream.close().await?;
    Ok(())
}

#[cfg(feature = "gateway-ws")]
fn required(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is required"))
}
