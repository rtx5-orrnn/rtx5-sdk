//! Gateway `/ws/v2` stream client.
//!
//! The gateway multiplexes several NATS-backed subjects onto one authenticated
//! socket. It is the third and widest of the RTX5 WebSocket surfaces:
//!
//! | | `feed` | `gateway-ws` | `websocket-v1` |
//! |---|---|---|---|
//! | service | bridge | gateway | manager backend |
//! | credential | `X-Broker-Token` | `Authorization: Bearer` JWT | access cookie |
//! | account state | no | positions, account, metrics | positions, deals, account |
//! | market data | quotes, candles | ticks, candles | ticks |
//! | ordering | none | none | per-scope delivery sequence |
//!
//! Account channels require a JWT; the server derives broker and role scope
//! from its claims. Public channels work without one, so an unauthenticated
//! connection silently yields market data only -- it does not fail loudly.
//!
//! Like the rest of this SDK, the token is sent only as a header. The gateway
//! also accepts `?token=`, but URL credentials leak through proxies, access
//! logs, telemetry, traces, and errors, so this client never uses that form.
//!
//! There is no delivery sequence, no snapshot/delta marking, and no replay.
//! Every reconnect requires REST reconciliation before later events are
//! trusted, and no gap-free claim can be made.

use crate::{Result, Rtx5Client, Rtx5Error};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderName, HeaderValue};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use url::Url;
use zeroize::Zeroizing;

const STREAM_PATH: &str = "/ws/v2";
const AUTHORIZATION_HEADER: &str = "authorization";

/// The server rejects any client frame over 64 KiB, so control frames are
/// bounded well below that before they are sent.
const MAX_CONTROL_BYTES: usize = 16 * 1024;
const DEFAULT_MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_SYMBOL_LEN: usize = 64;
const MAX_BEARER_TOKEN_LEN: usize = 8192;
const SYMBOL_EXTRA_CHARS: &str = "._-/+#:";
/// Candle symbols may not contain `.`: the server requires a candle channel to
/// split into exactly three parts, so a dotted symbol would be rejected.
const CANDLE_SYMBOL_EXTRA_CHARS: &str = "_-/+#:";
const TIMEFRAMES: &[&str] = &["1m", "5m", "15m", "30m", "1h", "4h", "1d"];

const UPGRADE_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// A subscribable gateway channel.
///
/// This is an enum rather than a free string so an unroutable channel cannot be
/// constructed. `orders`, `deals`, and `depth` are deliberately absent: the
/// gateway parses them and then answers
/// `Channel unavailable: live subscription is not supported`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GatewayChannel {
    /// `positions.<login>` -- requires a JWT.
    Positions(i64),
    /// `account.<login>` -- requires a JWT.
    Account(i64),
    /// `metrics.<login>` -- requires a JWT.
    Metrics(i64),
    /// `ticks.<symbol>` -- public.
    Ticks(String),
    /// `candles.<symbol>.<timeframe>` -- public.
    Candles(String, String),
}

impl GatewayChannel {
    /// Validate and render the wire channel string.
    pub fn to_wire(&self) -> Result<String> {
        match self {
            Self::Positions(login) => Ok(format!("positions.{}", account_login(*login)?)),
            Self::Account(login) => Ok(format!("account.{}", account_login(*login)?)),
            Self::Metrics(login) => Ok(format!("metrics.{}", account_login(*login)?)),
            Self::Ticks(symbol) => Ok(format!("ticks.{}", symbol_for(symbol, false)?)),
            Self::Candles(symbol, timeframe) => {
                validate_timeframe(timeframe)?;
                Ok(format!("candles.{}.{timeframe}", symbol_for(symbol, true)?))
            }
        }
    }

    /// Whether the gateway will require JWT claims for this channel.
    pub fn requires_authentication(&self) -> bool {
        matches!(
            self,
            Self::Positions(_) | Self::Account(_) | Self::Metrics(_)
        )
    }
}

impl fmt::Display for GatewayChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.to_wire() {
            Ok(wire) => f.write_str(&wire),
            Err(_) => f.write_str("<invalid channel>"),
        }
    }
}

/// One decoded gateway frame.
#[derive(Clone, Debug)]
pub enum GatewayMessage {
    /// A payload for a subscribed channel.
    Data { channel: String, data: Value },
    /// The gateway accepted a subscription. There is no matching frame for
    /// `unsubscribe`, which the server applies without acknowledging.
    Subscribed { channel: String },
    /// The trade-capability handshake the gateway sends once on connect,
    /// before any subscription.
    Capabilities(Value),
    /// A server-side rejection. A failed subscribe arrives here, not as an
    /// error from [`GatewayStream::subscribe`], because the gateway
    /// acknowledges control frames asynchronously.
    Error { channel: String, message: String },
    /// A frame that matched no known shape, preserved so a server-side format
    /// change is visible instead of silent.
    Other(Value),
}

/// Builder for [`GatewayStream`]. Obtain one from [`Rtx5Client::gateway_stream`].
pub struct GatewayStreamBuilder {
    client: Rtx5Client,
    gateway_base_url: Option<String>,
    bearer_token: Option<Zeroizing<String>>,
    max_message_bytes: usize,
}

impl fmt::Debug for GatewayStreamBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GatewayStreamBuilder")
            .field("gateway_base_url", &self.gateway_base_url)
            .field("bearer_token", &"<redacted>")
            .field("max_message_bytes", &self.max_message_bytes)
            .finish()
    }
}

impl GatewayStreamBuilder {
    pub(crate) fn new(client: Rtx5Client) -> Self {
        Self {
            client,
            gateway_base_url: None,
            bearer_token: None,
            max_message_bytes: DEFAULT_MAX_MESSAGE_BYTES,
        }
    }

    /// Override the gateway origin configured on the client.
    pub fn gateway_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.gateway_base_url = Some(base_url.into());
        self
    }

    /// Override the gateway JWT configured on the client.
    pub fn bearer_token(mut self, token: impl Into<String>) -> Self {
        self.bearer_token = Some(Zeroizing::new(token.into()));
        self
    }

    /// Largest accepted inbound message. Zero restores the 8 MiB default.
    pub fn max_message_bytes(mut self, max_message_bytes: usize) -> Self {
        self.max_message_bytes = if max_message_bytes == 0 {
            DEFAULT_MAX_MESSAGE_BYTES
        } else {
            max_message_bytes
        };
        self
    }

    /// Open the gateway socket.
    ///
    /// Connecting without a token succeeds and yields public channels only.
    /// Use [`GatewayStream::is_authenticated`] to check before subscribing to
    /// an account channel.
    pub async fn connect(self) -> Result<GatewayStream> {
        let base = match self.gateway_base_url.as_deref() {
            Some(raw) => {
                let mut url = Url::parse(raw)?;
                url.set_query(None);
                url.set_fragment(None);
                url
            }
            None => self
                .client
                .inner
                .gateway_base_url
                .clone()
                .ok_or(Rtx5Error::MissingConfig("gateway_base_url"))?,
        };

        let token = self
            .bearer_token
            .clone()
            .or_else(|| self.client.inner.gateway_bearer_token.clone());
        if let Some(token) = token.as_deref() {
            validate_bearer_token(token)?;
        }

        let url = stream_url(&base)?;
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| Rtx5Error::InvalidInput("invalid gateway endpoint".into()))?;
        if let Some(token) = token.as_deref() {
            request.headers_mut().insert(
                HeaderName::from_static(AUTHORIZATION_HEADER),
                header_value(&format!("Bearer {token}"))?,
            );
        }

        let config = WebSocketConfig::default()
            .max_message_size(Some(self.max_message_bytes))
            .max_frame_size(Some(self.max_message_bytes))
            .accept_unmasked_frames(false);

        let (stream, _response) = tokio::time::timeout(
            UPGRADE_TIMEOUT,
            tokio_tungstenite::connect_async_tls_with_config(request, Some(config), false, None),
        )
        .await
        .map_err(|_| Rtx5Error::WebSocketUpgrade { status: None })?
        .map_err(map_upgrade_error)?;

        let (sink, source) = stream.split();
        Ok(GatewayStream {
            sink: Mutex::new(Some(sink)),
            source: Mutex::new(Some(source)),
            connected: AtomicBool::new(true),
            authenticated: token.is_some(),
            endpoint: url,
        })
    }
}

/// A connected gateway `/ws/v2` stream.
pub struct GatewayStream {
    sink: Mutex<Option<SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>>>,
    source: Mutex<Option<SplitStream<WebSocketStream<MaybeTlsStream<TcpStream>>>>>,
    connected: AtomicBool,
    authenticated: bool,
    endpoint: Url,
}

impl fmt::Debug for GatewayStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The endpoint never carries a credential: the token is header-only and
        // `stream_url` refuses to keep an inherited query.
        f.debug_struct("GatewayStream")
            .field("endpoint", &self.endpoint.as_str())
            .field("connected", &self.is_connected())
            .field("authenticated", &self.authenticated)
            .finish()
    }
}

impl GatewayStream {
    /// Whether the socket is still usable.
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    /// Whether a JWT was presented at connect. Account channels need one.
    pub fn is_authenticated(&self) -> bool {
        self.authenticated
    }

    /// The endpoint this stream connected to.
    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    /// Subscribe to `channel`.
    ///
    /// Returning `Ok` means the request was written, not that the gateway
    /// accepted it: a rejection arrives later as [`GatewayMessage::Error`].
    /// Subscribing to an account channel without a token is rejected locally,
    /// because the server's answer would otherwise be the only signal.
    pub async fn subscribe(&self, channel: &GatewayChannel) -> Result<()> {
        if channel.requires_authentication() && !self.authenticated {
            return Err(Rtx5Error::MissingToken);
        }
        self.send_control("subscribe", channel).await
    }

    /// Unsubscribe from `channel`.
    pub async fn unsubscribe(&self, channel: &GatewayChannel) -> Result<()> {
        self.send_control("unsubscribe", channel).await
    }

    /// Receive the next frame. Returns `Ok(None)` once the peer closes cleanly.
    pub async fn recv(&self) -> Result<Option<GatewayMessage>> {
        if !self.is_connected() {
            return Err(Rtx5Error::NotConnected);
        }
        let mut guard = self.source.lock().await;
        let source = guard.as_mut().ok_or(Rtx5Error::NotConnected)?;
        loop {
            match source.next().await {
                Some(Ok(Message::Text(text))) => {
                    let value: Value =
                        serde_json::from_str(&text).map_err(|_| Rtx5Error::ResponseDecode)?;
                    return Ok(Some(decode_message(value)));
                }
                // The gateway is a text protocol. A binary frame is a contract
                // break, not something to guess at.
                Some(Ok(Message::Binary(_))) => {
                    self.fail(&mut guard);
                    return Err(Rtx5Error::InvalidInput(
                        "gateway sent a binary frame; expected text".into(),
                    ));
                }
                Some(Ok(Message::Close(frame))) => {
                    self.fail(&mut guard);
                    let code = frame.map(|frame| u16::from(frame.code));
                    return match code {
                        Some(code) if code != 1000 => {
                            Err(Rtx5Error::WebSocketClosed { code: Some(code) })
                        }
                        _ => Ok(None),
                    };
                }
                Some(Ok(_)) => continue,
                Some(Err(_)) => {
                    self.fail(&mut guard);
                    return Err(Rtx5Error::WebSocketTransport);
                }
                None => {
                    self.fail(&mut guard);
                    return Ok(None);
                }
            }
        }
    }

    /// Send a WebSocket ping.
    pub async fn ping(&self) -> Result<()> {
        self.send_message(Message::Ping(Vec::new().into())).await
    }

    /// Close the socket. Idempotent.
    pub async fn close(&self) -> Result<()> {
        self.connected.store(false, Ordering::Release);
        let sink = self.sink.lock().await.take();
        if let Some(mut sink) = sink {
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, sink.close()).await;
        }
        *self.source.lock().await = None;
        Ok(())
    }

    async fn send_control(&self, action: &str, channel: &GatewayChannel) -> Result<()> {
        let wire = channel.to_wire()?;
        // The gateway decodes control frames with DisallowUnknownFields, so the
        // object carries exactly the two fields it declares.
        let mut body = Map::new();
        body.insert("action".into(), Value::String(action.into()));
        body.insert("channel".into(), Value::String(wire));
        let text = serde_json::to_string(&Value::Object(body))
            .map_err(|_| Rtx5Error::InvalidInput("could not encode gateway control".into()))?;
        if text.len() > MAX_CONTROL_BYTES {
            return Err(Rtx5Error::InvalidInput(
                "gateway control is too large".into(),
            ));
        }
        self.send_message(Message::Text(text.into())).await
    }

    async fn send_message(&self, message: Message) -> Result<()> {
        if !self.is_connected() {
            return Err(Rtx5Error::NotConnected);
        }
        let mut guard = self.sink.lock().await;
        let sink = guard.as_mut().ok_or(Rtx5Error::NotConnected)?;
        match tokio::time::timeout(WRITE_TIMEOUT, sink.send(message)).await {
            Ok(Ok(())) => Ok(()),
            _ => {
                self.connected.store(false, Ordering::Release);
                *guard = None;
                Err(Rtx5Error::WebSocketTransport)
            }
        }
    }

    fn fail<T>(&self, guard: &mut Option<T>) {
        self.connected.store(false, Ordering::Release);
        *guard = None;
    }
}

impl Rtx5Client {
    /// Build a gateway `/ws/v2` stream client.
    ///
    /// Requires `gateway_base_url`. `gateway_bearer_token` is required only for
    /// account channels.
    pub fn gateway_stream(&self) -> GatewayStreamBuilder {
        GatewayStreamBuilder::new(self.clone())
    }
}

fn decode_message(value: Value) -> GatewayMessage {
    let object = match value.as_object() {
        Some(object) => object,
        None => return GatewayMessage::Other(value),
    };
    let channel = object.get("channel").and_then(Value::as_str);
    match object.get("type").and_then(Value::as_str) {
        Some("error") => {
            return GatewayMessage::Error {
                channel: channel.unwrap_or_default().to_string(),
                message: object
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            };
        }
        // A data envelope carries the channel outside the payload, so a
        // `subscribed` ack is only an ack when it has no `data` of its own.
        Some("subscribed") if object.get("data").is_none() => {
            if let Some(channel) = channel {
                return GatewayMessage::Subscribed {
                    channel: channel.to_string(),
                };
            }
        }
        Some("capabilities_v1") => return GatewayMessage::Capabilities(value),
        _ => {}
    }
    match (channel, object.get("data")) {
        (Some(channel), Some(data)) => GatewayMessage::Data {
            channel: channel.to_string(),
            data: data.clone(),
        },
        _ => GatewayMessage::Other(value),
    }
}

fn stream_url(base: &Url) -> Result<Url> {
    let mut url = base.clone();
    let scheme = match url.scheme() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        _ => return Err(Rtx5Error::InvalidInput("invalid gateway endpoint".into())),
    };
    url.set_scheme(scheme)
        .map_err(|_| Rtx5Error::InvalidInput("invalid gateway endpoint".into()))?;
    url.set_path(STREAM_PATH);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

fn account_login(login: i64) -> Result<i64> {
    // The gateway requires a positive decimal login and rejects anything else
    // before it authorizes or maps a NATS subject.
    if login <= 0 {
        return Err(Rtx5Error::InvalidInput(
            "account login must be a positive number".into(),
        ));
    }
    Ok(login)
}

fn symbol_for(symbol: &str, candle: bool) -> Result<String> {
    let trimmed = symbol.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SYMBOL_LEN {
        return Err(Rtx5Error::InvalidInput("symbol is required".into()));
    }
    let allowed = if candle {
        CANDLE_SYMBOL_EXTRA_CHARS
    } else {
        SYMBOL_EXTRA_CHARS
    };
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || allowed.contains(c))
    {
        return Err(Rtx5Error::InvalidInput(if candle {
            "candle symbol contains invalid characters (`.` is not allowed)".into()
        } else {
            "symbol contains invalid characters".into()
        }));
    }
    Ok(trimmed.to_ascii_uppercase())
}

fn validate_timeframe(timeframe: &str) -> Result<()> {
    if TIMEFRAMES.contains(&timeframe) {
        return Ok(());
    }
    Err(Rtx5Error::InvalidInput(
        "timeframe must be one of: 1m 5m 15m 30m 1h 4h 1d".into(),
    ))
}

fn validate_bearer_token(token: &str) -> Result<()> {
    if token.is_empty() {
        return Err(Rtx5Error::MissingToken);
    }
    if token.len() > MAX_BEARER_TOKEN_LEN {
        return Err(Rtx5Error::InvalidInput("gateway token is too long".into()));
    }
    Ok(())
}

fn header_value(value: &str) -> Result<HeaderValue> {
    let mut header = HeaderValue::from_str(value)
        .map_err(|_| Rtx5Error::InvalidInput("invalid header".into()))?;
    header.set_sensitive(true);
    Ok(header)
}

fn map_upgrade_error(error: tokio_tungstenite::tungstenite::Error) -> Rtx5Error {
    match error {
        tokio_tungstenite::tungstenite::Error::Http(response) => Rtx5Error::WebSocketUpgrade {
            status: Some(response.status().as_u16()),
        },
        _ => Rtx5Error::WebSocketUpgrade { status: None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_channels_render_and_declare_their_auth_requirement() {
        assert_eq!(
            GatewayChannel::Positions(10019).to_wire().unwrap(),
            "positions.10019"
        );
        // `account` is the client spelling; the gateway maps it to
        // `rtx5.accounts.<login>` on its side.
        assert_eq!(
            GatewayChannel::Account(10019).to_wire().unwrap(),
            "account.10019"
        );
        assert_eq!(
            GatewayChannel::Metrics(10019).to_wire().unwrap(),
            "metrics.10019"
        );
        assert!(GatewayChannel::Positions(1).requires_authentication());
        assert!(!GatewayChannel::Ticks("EURUSD".into()).requires_authentication());
    }

    #[test]
    fn non_positive_logins_are_rejected_before_the_wire() {
        assert!(GatewayChannel::Positions(0).to_wire().is_err());
        assert!(GatewayChannel::Positions(-1).to_wire().is_err());
        assert!(GatewayChannel::Account(-10019).to_wire().is_err());
    }

    #[test]
    fn public_channels_normalize_the_symbol() {
        assert_eq!(
            GatewayChannel::Ticks(" eurusd ".into()).to_wire().unwrap(),
            "ticks.EURUSD"
        );
        assert_eq!(
            GatewayChannel::Candles("gbpusd".into(), "1m".into())
                .to_wire()
                .unwrap(),
            "candles.GBPUSD.1m"
        );
    }

    #[test]
    fn dotted_symbols_are_allowed_for_ticks_but_not_candles() {
        // The gateway joins every part after `ticks.`, so a dot is fine there.
        assert_eq!(
            GatewayChannel::Ticks("us500.cash".into())
                .to_wire()
                .unwrap(),
            "ticks.US500.CASH"
        );
        // A candle channel must split into exactly three parts, so a dotted
        // symbol would be rejected by the server. Fail locally instead.
        assert!(
            GatewayChannel::Candles("us500.cash".into(), "1m".into())
                .to_wire()
                .is_err()
        );
    }

    #[test]
    fn wildcards_and_spaces_never_reach_a_nats_subject() {
        for bad in ["EUR*", "EUR>", "EUR USD", "", "  "] {
            assert!(
                GatewayChannel::Ticks(bad.into()).to_wire().is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn candle_timeframe_is_checked_against_the_allowlist() {
        assert!(
            GatewayChannel::Candles("EURUSD".into(), "M1".into())
                .to_wire()
                .is_err()
        );
        assert!(
            GatewayChannel::Candles("EURUSD".into(), "1m".into())
                .to_wire()
                .is_ok()
        );
    }

    #[test]
    fn stream_url_upgrades_scheme_and_drops_inherited_query() {
        let mut base = Url::parse("https://gateway.example.com").unwrap();
        base.set_query(Some("token=leaked"));
        let url = stream_url(&base).unwrap();
        assert_eq!(url.scheme(), "wss");
        assert_eq!(url.path(), "/ws/v2");
        assert_eq!(url.query(), None);
        assert!(!url.as_str().contains("leaked"));
    }

    #[test]
    fn data_error_and_unknown_frames_are_told_apart() {
        let data = decode_message(
            serde_json::json!({"channel": "positions.10019", "data": {"ticket": 1}}),
        );
        match data {
            GatewayMessage::Data { channel, data } => {
                assert_eq!(channel, "positions.10019");
                assert_eq!(data["ticket"], 1);
            }
            other => panic!("expected data, got {other:?}"),
        }

        let error = decode_message(serde_json::json!({
            "type": "error",
            "channel": "deals",
            "message": "Channel unavailable: live subscription is not supported"
        }));
        match error {
            GatewayMessage::Error { channel, message } => {
                assert_eq!(channel, "deals");
                assert!(message.contains("not supported"));
            }
            other => panic!("expected error, got {other:?}"),
        }

        assert!(matches!(
            decode_message(serde_json::json!({"hello": "world"})),
            GatewayMessage::Other(_)
        ));
    }

    #[test]
    fn handshake_and_ack_frames_observed_on_the_live_gateway_are_typed() {
        match decode_message(serde_json::json!({"type": "subscribed", "channel": "ticks.EURUSD"})) {
            GatewayMessage::Subscribed { channel } => assert_eq!(channel, "ticks.EURUSD"),
            other => panic!("expected an ack, got {other:?}"),
        }

        match decode_message(serde_json::json!({
            "type": "capabilities_v1",
            "version": 1,
            "capabilities": {"place_order_v1": {"enabled": false}},
        })) {
            GatewayMessage::Capabilities(value) => assert_eq!(value["version"], 1),
            other => panic!("expected capabilities, got {other:?}"),
        }

        // A payload that happens to be typed `subscribed` is still data when it
        // carries its own `data` envelope.
        match decode_message(
            serde_json::json!({"type": "subscribed", "channel": "positions.1", "data": {"a": 1}}),
        ) {
            GatewayMessage::Data { channel, .. } => assert_eq!(channel, "positions.1"),
            other => panic!("expected data, got {other:?}"),
        }
    }

    #[test]
    fn bearer_token_is_bounded_and_non_empty() {
        assert!(validate_bearer_token("").is_err());
        assert!(validate_bearer_token("jwt").is_ok());
        assert!(validate_bearer_token(&"j".repeat(MAX_BEARER_TOKEN_LEN + 1)).is_err());
    }

    #[test]
    fn header_value_is_sensitive_and_rejects_injection() {
        assert!(header_value("Bearer abc").unwrap().is_sensitive());
        assert!(header_value("Bearer abc\r\nX-Evil: 1").is_err());
    }
}
