//! End-to-end gateway `/ws/v2` tests against a real local WebSocket server.

#![cfg(feature = "gateway-ws")]

use futures_util::{SinkExt, StreamExt};
use rtx5_sdk::{GatewayChannel, GatewayMessage, Rtx5Client};
use serde_json::{Value, json};
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

struct Handshake {
    path_and_query: String,
    authorization: Option<String>,
}

async fn serve(
    replies: Vec<Message>,
    expected_controls: usize,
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
                captured = Some(Handshake {
                    path_and_query: request
                        .uri()
                        .path_and_query()
                        .map(|value| value.to_string())
                        .unwrap_or_default(),
                    authorization: request
                        .headers()
                        .get("authorization")
                        .and_then(|value| value.to_str().ok())
                        .map(str::to_string),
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
        if expected_controls > 0 {
            while let Some(Ok(message)) = peer.next().await {
                match message {
                    Message::Text(text) => controls.push(text.to_string()),
                    Message::Close(_) => break,
                    _ => {}
                }
                if controls.len() == expected_controls {
                    break;
                }
            }
        }
        let _ = controls_tx.send(controls);
    });

    (address, handshake_rx, controls_rx)
}

fn client(address: SocketAddr, token: Option<&str>) -> Rtx5Client {
    let mut builder = Rtx5Client::builder()
        .base_url("http://127.0.0.1:1")
        .gateway_base_url(format!("http://{address}"))
        .allow_insecure_http(true);
    if let Some(token) = token {
        builder = builder.gateway_bearer_token(token);
    }
    builder.build().unwrap()
}

#[tokio::test]
async fn the_jwt_travels_as_a_bearer_header_and_never_in_the_url() {
    let (address, handshake, _controls) = serve(Vec::new(), 0).await;
    let stream = client(address, Some("jwt-abc"))
        .gateway_stream()
        .connect()
        .await
        .unwrap();

    let handshake = handshake.await.unwrap();
    assert_eq!(handshake.authorization.as_deref(), Some("Bearer jwt-abc"));
    assert_eq!(handshake.path_and_query, "/ws/v2");
    assert!(!handshake.path_and_query.contains("jwt-abc"));
    assert!(!handshake.path_and_query.contains("token="));

    assert!(stream.is_authenticated());
    stream.close().await.unwrap();
}

#[tokio::test]
async fn connecting_without_a_token_succeeds_but_blocks_account_channels() {
    let (address, handshake, _controls) = serve(Vec::new(), 0).await;
    let stream = client(address, None)
        .gateway_stream()
        .connect()
        .await
        .unwrap();

    // The gateway accepts an anonymous upgrade and downgrades to public
    // channels, so the SDK must not pretend the connection failed.
    assert!(handshake.await.unwrap().authorization.is_none());
    assert!(stream.is_connected());
    assert!(!stream.is_authenticated());

    // An account channel is refused locally: otherwise the only signal would be
    // an async server error that is easy to miss.
    assert!(
        stream
            .subscribe(&GatewayChannel::Positions(10019))
            .await
            .is_err()
    );
    // Public channels still work.
    assert!(
        stream
            .subscribe(&GatewayChannel::Ticks("EURUSD".into()))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn control_frames_carry_exactly_action_and_channel() {
    let (address, _handshake, controls) = serve(Vec::new(), 3).await;
    let stream = client(address, Some("jwt-abc"))
        .gateway_stream()
        .connect()
        .await
        .unwrap();

    stream
        .subscribe(&GatewayChannel::Positions(10019))
        .await
        .unwrap();
    stream
        .subscribe(&GatewayChannel::Candles("gbpusd".into(), "1m".into()))
        .await
        .unwrap();
    stream
        .unsubscribe(&GatewayChannel::Positions(10019))
        .await
        .unwrap();

    let parsed: Vec<Value> = controls
        .await
        .unwrap()
        .iter()
        .map(|text| serde_json::from_str(text).unwrap())
        .collect();

    // The gateway decodes with DisallowUnknownFields, so any extra key would
    // make it drop the frame silently.
    assert_eq!(
        parsed[0],
        json!({"action": "subscribe", "channel": "positions.10019"})
    );
    assert_eq!(
        parsed[1],
        json!({"action": "subscribe", "channel": "candles.GBPUSD.1m"})
    );
    assert_eq!(
        parsed[2],
        json!({"action": "unsubscribe", "channel": "positions.10019"})
    );
}

#[tokio::test]
async fn data_and_error_frames_are_decoded_separately() {
    let replies = vec![
        Message::Text(
            json!({"channel": "positions.10019", "data": {"ticket": 77, "profit": "12.50"}})
                .to_string()
                .into(),
        ),
        Message::Text(
            json!({"type": "error", "channel": "deals",
                   "message": "Channel unavailable: live subscription is not supported"})
            .to_string()
            .into(),
        ),
    ];
    let (address, _handshake, _controls) = serve(replies, 0).await;
    let stream = client(address, Some("jwt-abc"))
        .gateway_stream()
        .connect()
        .await
        .unwrap();

    match stream.recv().await.unwrap().unwrap() {
        GatewayMessage::Data { channel, data } => {
            assert_eq!(channel, "positions.10019");
            assert_eq!(data["ticket"], 77);
        }
        other => panic!("expected data, got {other:?}"),
    }

    match stream.recv().await.unwrap().unwrap() {
        GatewayMessage::Error { channel, message } => {
            assert_eq!(channel, "deals");
            assert!(message.contains("not supported"));
        }
        other => panic!("expected error, got {other:?}"),
    }

    stream.close().await.unwrap();
}

#[tokio::test]
async fn a_closed_peer_ends_the_stream_and_fails_later_calls() {
    let (address, _handshake, _controls) = serve(vec![Message::Close(None)], 0).await;
    let stream = client(address, Some("jwt-abc"))
        .gateway_stream()
        .connect()
        .await
        .unwrap();

    assert!(stream.recv().await.unwrap().is_none());
    assert!(!stream.is_connected());
    assert!(stream.recv().await.is_err());
    assert!(
        stream
            .subscribe(&GatewayChannel::Ticks("EURUSD".into()))
            .await
            .is_err()
    );
}
