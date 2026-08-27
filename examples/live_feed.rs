#[cfg(not(feature = "feed"))]
fn main() {
    eprintln!("run with: cargo run --example live_feed --features feed");
}

#[cfg(feature = "feed")]
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rtx5_sdk::{FeedMessage, Rtx5Client};

    // The feed credential belongs in the CRM/AUJ backend. The browser never
    // receives the broker feed token and never connects to the bridge itself.
    let client = Rtx5Client::builder()
        .base_url(required("RTX5_BASE_URL")?)
        .market_data_base_url(required("RTX5_MARKET_DATA_BASE_URL")?)
        .broker_feed_token(required("RTX5_BROKER_FEED_TOKEN")?)
        .broker_id(required("RTX5_BROKER_ID")?)
        .build()?;

    // Symbols given here are auto-subscribed by the server on connect, so the
    // first quotes arrive without a second round trip.
    let feed = client
        .live_market_data()
        .symbols(["EURUSD", "XAUUSD"])
        .connect()
        .await?;
    println!("connected to {}", feed.endpoint());

    feed.subscribe_candles(["EURUSD"], "1m").await?;

    // The feed has no delivery sequence and no replay: a quote is the latest
    // observed price, never an authoritative event. Never derive position or
    // account state from it -- use REST, or the manager websocket-v1 stream.
    let mut seen = 0u32;
    while let Some(message) = feed.recv().await? {
        match message {
            FeedMessage::Json(value) => {
                let kind = value
                    .get("type")
                    .and_then(|value| value.as_str())
                    .unwrap_or("quote");
                println!("{kind}: {value}");
            }
            FeedMessage::Text(text) => println!("non-json frame: {text}"),
        }
        seen += 1;
        if seen == 20 {
            break;
        }
    }

    feed.close().await?;
    Ok(())
}

#[cfg(feature = "feed")]
fn required(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is required"))
}
