//! End-to-end feed tests against a real local WebSocket server.
//!
//! The unit tests in `src/feed.rs` cover URL and validation shape only. These
//! drive an actual socket so the handshake headers, the control-frame wire
//! format, and the receive path are proven rather than assumed.

#![cfg(feature = "feed")]

use futures_util::{SinkExt, StreamExt};
use rtx5_sdk::{FeedMessage, Rtx5Client};
use serde_json::{Value, json};
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

/// Captured handshake details from the first client connection.
struct Handshake {
    path_and_query: String,
    broker_token: Option<String>,
    broker_id: Option<String>,
}

/// Start a one-shot feed server. It reports the handshake, then hands every
/// client control frame to `on_control`, whose replies are sent back.
async fn serve(
    replies: Vec<Message>,
) -> (
    SocketAddr,
    oneshot::Receiver<Handshake>,
    oneshot::Receiver<Vec<String>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (handshake_tx, handshake_rx) = oneshot::channel();
    let (controls_tx, controls_rx) = oneshot::channel();

    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut captured = None;
        let mut peer =
            tokio_tungstenite::accept_hdr_async(socket, |request: &Request, response: Response| {
                let header = |name: &str| {
                    request
                        .headers()
                        .get(name)
                        .and_then(|value| value.to_str().ok())
                        .map(str::to_string)
                };
                captured = Some(Handshake {
                    path_and_query: request
                        .uri()
                        .path_and_query()
                        .map(|value| value.to_string())
                        .unwrap_or_default(),
                    broker_token: header("x-broker-token"),
                    broker_id: header("x-broker-id"),
                });
                Ok(response)
            })
            .await
            .unwrap();
        let _ = handshake_tx.send(captured.take().unwrap());

        for reply in replies {
            let _ = peer.send(reply).await;
        }

        let mut controls = Vec::new();
        while let Some(Ok(message)) = peer.next().await {
            match message {
                Message::Text(text) => controls.push(text.to_string()),
                Message::Close(_) => break,
                _ => {}
            }
            if controls.len() == 4 {
                break;
            }
        }
        let _ = controls_tx.send(controls);
    });

    (address, handshake_rx, controls_rx)
}

fn client(address: SocketAddr) -> Rtx5Client {
    Rtx5Client::builder()
        .base_url("http://127.0.0.1:1")
        .market_data_base_url(format!("http://{address}"))
        .broker_feed_token("feed-token-abc")
        .broker_id("achiever-financials")
        .allow_insecure_http(true)
        .build()
        .unwrap()
}

#[tokio::test]
async fn handshake_sends_the_token_as_a_header_and_never_in_the_url() {
    let (address, handshake, _controls) = serve(Vec::new()).await;
    let client = client(address);

    let feed = client
        .live_market_data()
        .symbols(["eurusd", " xauusd "])
        .connect()
        .await
        .unwrap();

    let handshake = handshake.await.unwrap();
    assert_eq!(handshake.broker_token.as_deref(), Some("feed-token-abc"));
    assert_eq!(handshake.broker_id.as_deref(), Some("achiever-financials"));

    // Symbols are normalized into the query; the credential is not.
    assert_eq!(handshake.path_and_query, "/ws/feed?symbols=EURUSD%2CXAUUSD");
    assert!(!handshake.path_and_query.contains("feed-token-abc"));
    assert!(!handshake.path_and_query.contains("token="));

    assert!(feed.is_connected());
    feed.close().await.unwrap();
}

#[tokio::test]
async fn all_symbols_requests_the_full_entitlement() {
    let (address, handshake, _controls) = serve(Vec::new()).await;
    let feed = client(address)
        .live_market_data()
        .all_symbols(true)
        .connect()
        .await
        .unwrap();

    assert_eq!(handshake.await.unwrap().path_and_query, "/ws/feed?all=true");
    feed.close().await.unwrap();
}

#[tokio::test]
async fn control_frames_match_the_bridge_wire_format() {
    let (address, _handshake, controls) = serve(Vec::new()).await;
    let feed = client(address)
        .live_market_data()
        .all_symbols(true)
        .connect()
        .await
        .unwrap();

    feed.subscribe_ticks(["eurusd"]).await.unwrap();
    feed.subscribe_candles(["gbpusd"], "1m").await.unwrap();
    feed.unsubscribe_candles(["gbpusd"], None).await.unwrap();
    feed.unsubscribe_ticks(["eurusd"]).await.unwrap();

    let controls = controls.await.unwrap();
    let parsed: Vec<Value> = controls
        .iter()
        .map(|text| serde_json::from_str(text).unwrap())
        .collect();

    assert_eq!(
        parsed[0],
        json!({"type": "subscribe", "symbols": ["EURUSD"]})
    );
    assert_eq!(
        parsed[1],
        json!({"type": "subscribe_candles", "symbols": ["GBPUSD"], "tf": "1m"})
    );
    // Omitting the timeframe clears every timeframe, so `tf` must be absent
    // rather than sent as an empty string.
    assert_eq!(
        parsed[2],
        json!({"type": "unsubscribe_candles", "symbols": ["GBPUSD"]})
    );
    assert_eq!(
        parsed[3],
        json!({"type": "unsubscribe", "symbols": ["EURUSD"]})
    );
}

#[tokio::test]
async fn quotes_and_non_json_frames_both_survive_the_receive_path() {
    let replies = vec![
        Message::Text(
            json!({"type": "quote", "symbol": "EURUSD", "bid": 1.0842, "ask": 1.0843})
                .to_string()
                .into(),
        ),
        Message::Ping(Vec::new().into()),
        Message::Text("not-json".into()),
    ];
    let (address, _handshake, _controls) = serve(replies).await;
    let feed = client(address)
        .live_market_data()
        .all_symbols(true)
        .connect()
        .await
        .unwrap();

    match feed.recv().await.unwrap().unwrap() {
        FeedMessage::Json(value) => {
            assert_eq!(value["symbol"], "EURUSD");
            assert_eq!(value["bid"], 1.0842);
        }
        other => panic!("expected a quote, got {other:?}"),
    }

    // The ping is answered by the transport and never surfaces as a message.
    match feed.recv().await.unwrap().unwrap() {
        FeedMessage::Text(text) => assert_eq!(text, "not-json"),
        other => panic!("expected the raw text frame, got {other:?}"),
    }

    feed.close().await.unwrap();
}

#[tokio::test]
async fn a_closed_peer_ends_the_stream_and_marks_the_client_disconnected() {
    let (address, _handshake, _controls) = serve(vec![Message::Close(None)]).await;
    let feed = client(address)
        .live_market_data()
        .all_symbols(true)
        .connect()
        .await
        .unwrap();

    assert!(feed.recv().await.unwrap().is_none());
    assert!(!feed.is_connected());

    // Every later call fails fast instead of hanging on a dead socket.
    assert!(feed.recv().await.is_err());
    assert!(feed.subscribe_ticks(["eurusd"]).await.is_err());
}
