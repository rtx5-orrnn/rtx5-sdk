//! Live market-data feed client for the bridge `/ws/feed` endpoint.
//!
//! This is the quote/candle feed served by the bridge (market-data) service and
//! authenticated with a broker feed token. It is deliberately a different thing
//! from the Manager WebSocket v1 reconcile protocol:
//!
//! | | feed (`/ws/feed`) | manager (`/manager/ws/v1`) |
//! |---|---|---|
//! | service | bridge / market-data | manager backend |
//! | credential | `X-Broker-Token` header | `__Host-rtx5_manager_access` cookie |
//! | scope | quotes and candles | positions, deals, account, ticks |
//! | ordering | none | per-scope delivery sequence |
//!
//! The feed carries no delivery sequence, no snapshot/delta marking, and no
//! replay, so it must never be used to derive position or account state. Treat
//! every message as the latest observed quote, not as an authoritative event.
//!
//! Unlike the C++ SDK's `LiveMarketDataApi`, this client has no query-token
//! mode. The token is sent only as a header: URL credentials leak through
//! proxies, access logs, telemetry, traces, and errors.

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

const FEED_PATH: &str = "/ws/feed";
const BROKER_TOKEN_HEADER: &str = "x-broker-token";
const BROKER_ID_HEADER: &str = "x-broker-id";

/// Matches the C++ SDK default (8 MiB) so a candle backfill burst is not
/// truncated by a tighter client-side cap than the server assumes.
const DEFAULT_MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_SYMBOL_LEN: usize = 64;
const MAX_SYMBOLS: usize = 512;
const MAX_BROKER_TOKEN_LEN: usize = 4096;
const SYMBOL_EXTRA_CHARS: &str = "._-/+#:";

const UPGRADE_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Timeframes accepted by [`FeedClient::subscribe_candles`]. This is the same
/// set the C++ SDK validates; the server additionally accepts MT-style aliases
/// and `*`, but the SDK keeps the proven set so a typo fails locally instead of
/// silently subscribing to nothing.
const TIMEFRAMES: &[&str] = &["1m", "5m", "15m", "30m", "1h", "4h", "1d"];

/// One decoded feed frame.
#[derive(Clone, Debug)]
pub enum FeedMessage {
    /// A JSON payload: a quote, a candle, or a control acknowledgement.
    Json(Value),
    /// A text frame that was not valid JSON. Kept rather than dropped so a
    /// server-side format change is visible instead of silent.
    Text(String),
}

/// Builder for [`FeedClient`]. Obtain one from [`Rtx5Client::live_market_data`].
pub struct FeedClientBuilder {
    client: Rtx5Client,
    market_data_base_url: Option<String>,
    broker_token: Option<Zeroizing<String>>,
    broker_id: Option<String>,
    symbols: Vec<String>,
    all_symbols: bool,
    path: String,
    max_message_bytes: usize,
}

impl fmt::Debug for FeedClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeedClientBuilder")
            .field("market_data_base_url", &self.market_data_base_url)
            .field("broker_token", &"<redacted>")
            .field("broker_id", &self.broker_id)
            .field("symbols", &self.symbols)
            .field("all_symbols", &self.all_symbols)
            .field("path", &self.path)
            .field("max_message_bytes", &self.max_message_bytes)
            .finish()
    }
}

impl FeedClientBuilder {
    pub(crate) fn new(client: Rtx5Client) -> Self {
        Self {
            client,
            market_data_base_url: None,
            broker_token: None,
            broker_id: None,
            symbols: Vec::new(),
            all_symbols: false,
            path: FEED_PATH.to_string(),
            max_message_bytes: DEFAULT_MAX_MESSAGE_BYTES,
        }
    }

    /// Override the bridge origin configured on the client.
    pub fn market_data_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.market_data_base_url = Some(base_url.into());
        self
    }

    /// Override the broker feed token configured on the client.
    pub fn broker_token(mut self, token: impl Into<String>) -> Self {
        self.broker_token = Some(Zeroizing::new(token.into()));
        self
    }

    /// Override the broker id configured on the client.
    pub fn broker_id(mut self, broker_id: impl Into<String>) -> Self {
        self.broker_id = Some(broker_id.into());
        self
    }

    /// Symbols to auto-subscribe on connect. Mutually exclusive with
    /// [`FeedClientBuilder::all_symbols`].
    pub fn symbols<I, S>(mut self, symbols: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.symbols = symbols.into_iter().map(Into::into).collect();
        self
    }

    /// Auto-subscribe to every symbol the token is entitled to on connect.
    pub fn all_symbols(mut self, all_symbols: bool) -> Self {
        self.all_symbols = all_symbols;
        self
    }

    /// Override the feed path. Defaults to `/ws/feed`.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();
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

    /// Open the feed socket and apply the auto-subscription, if any.
    pub async fn connect(self) -> Result<FeedClient> {
        if self.all_symbols && !self.symbols.is_empty() {
            return Err(Rtx5Error::InvalidInput(
                "symbols and all_symbols are mutually exclusive".into(),
            ));
        }

        let base = match self.market_data_base_url.as_deref() {
            Some(raw) => parse_feed_base(raw)?,
            None => self
                .client
                .inner
                .market_data_base_url
                .clone()
                .ok_or(Rtx5Error::MissingConfig("market_data_base_url"))?,
        };

        let token = match self.broker_token.as_ref() {
            Some(token) => token.clone(),
            None => self
                .client
                .inner
                .broker_feed_token
                .clone()
                .ok_or(Rtx5Error::MissingToken)?,
        };
        validate_broker_token(&token)?;

        let broker_id = self
            .broker_id
            .clone()
            .or_else(|| self.client.inner.broker_id.clone());

        let normalized = if self.symbols.is_empty() {
            Vec::new()
        } else {
            normalize_symbols(&self.symbols)?
        };

        let url = feed_url(&base, &self.path, &normalized, self.all_symbols)?;
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| Rtx5Error::InvalidInput("invalid feed endpoint".into()))?;
        request.headers_mut().insert(
            HeaderName::from_static(BROKER_TOKEN_HEADER),
            header_value(&token)?,
        );
        if let Some(broker_id) = broker_id.as_deref().filter(|value| !value.is_empty()) {
            request.headers_mut().insert(
                HeaderName::from_static(BROKER_ID_HEADER),
                header_value(broker_id)?,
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
        Ok(FeedClient {
            sink: Mutex::new(Some(sink)),
            source: Mutex::new(Some(source)),
            connected: AtomicBool::new(true),
            endpoint: url,
        })
    }
}

/// A connected live market-data feed.
///
/// The socket is split, so a subscription control can be sent while
/// [`FeedClient::recv`] is pending. Any transport failure marks the client
/// disconnected; reconnect by building a new client.
pub struct FeedClient {
    sink: Mutex<Option<SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>>>,
    source: Mutex<Option<SplitStream<WebSocketStream<MaybeTlsStream<TcpStream>>>>>,
    connected: AtomicBool,
    endpoint: Url,
}

impl fmt::Debug for FeedClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The endpoint never carries a credential: the token is header-only and
        // `feed_url` refuses to build a URL with a foreign query.
        f.debug_struct("FeedClient")
            .field("endpoint", &self.endpoint.as_str())
            .field("connected", &self.is_connected())
            .finish()
    }
}

impl FeedClient {
    /// Whether the socket is still usable.
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    /// The feed endpoint this client connected to.
    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    /// Subscribe to quote updates for `symbols`.
    pub async fn subscribe_ticks<I, S>(&self, symbols: I) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let symbols = collect_symbols(symbols)?;
        self.send_control("subscribe", &symbols, None).await
    }

    /// Stop quote updates for `symbols`.
    pub async fn unsubscribe_ticks<I, S>(&self, symbols: I) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let symbols = collect_symbols(symbols)?;
        self.send_control("unsubscribe", &symbols, None).await
    }

    /// Subscribe to candle updates for `symbols` at `timeframe`.
    pub async fn subscribe_candles<I, S>(&self, symbols: I, timeframe: &str) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        validate_timeframe(timeframe)?;
        let symbols = collect_symbols(symbols)?;
        self.send_control("subscribe_candles", &symbols, Some(timeframe))
            .await
    }

    /// Stop candle updates for `symbols`. `timeframe` of `None` clears every
    /// timeframe for those symbols.
    pub async fn unsubscribe_candles<I, S>(&self, symbols: I, timeframe: Option<&str>) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if let Some(timeframe) = timeframe {
            validate_timeframe(timeframe)?;
        }
        let symbols = collect_symbols(symbols)?;
        self.send_control("unsubscribe_candles", &symbols, timeframe)
            .await
    }

    /// Receive the next feed message.
    ///
    /// Returns `Ok(None)` once the peer closes cleanly. Ping/Pong frames are
    /// handled by the transport and never surface here.
    pub async fn recv(&self) -> Result<Option<FeedMessage>> {
        if !self.is_connected() {
            return Err(Rtx5Error::NotConnected);
        }
        let mut guard = self.source.lock().await;
        let source = guard.as_mut().ok_or(Rtx5Error::NotConnected)?;
        loop {
            match source.next().await {
                Some(Ok(Message::Text(text))) => {
                    let text = text.to_string();
                    return Ok(Some(match serde_json::from_str::<Value>(&text) {
                        Ok(value) => FeedMessage::Json(value),
                        Err(_) => FeedMessage::Text(text),
                    }));
                }
                // The feed is a text protocol. A binary frame is a contract
                // break, not something to guess at.
                Some(Ok(Message::Binary(_))) => {
                    self.mark_disconnected();
                    *guard = None;
                    return Err(Rtx5Error::InvalidInput(
                        "feed sent a binary frame; expected text".into(),
                    ));
                }
                Some(Ok(Message::Close(frame))) => {
                    self.mark_disconnected();
                    *guard = None;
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
                    self.mark_disconnected();
                    *guard = None;
                    return Err(Rtx5Error::WebSocketTransport);
                }
                None => {
                    self.mark_disconnected();
                    *guard = None;
                    return Ok(None);
                }
            }
        }
    }

    /// Receive the next message, requiring it to be JSON.
    pub async fn recv_json(&self) -> Result<Option<Value>> {
        match self.recv().await? {
            Some(FeedMessage::Json(value)) => Ok(Some(value)),
            Some(FeedMessage::Text(_)) => Err(Rtx5Error::ResponseDecode),
            None => Ok(None),
        }
    }

    /// Send a WebSocket ping.
    pub async fn ping(&self) -> Result<()> {
        self.send_message(Message::Ping(Vec::new().into())).await
    }

    /// Close the socket. Idempotent.
    pub async fn close(&self) -> Result<()> {
        self.mark_disconnected();
        let sink = self.sink.lock().await.take();
        if let Some(mut sink) = sink {
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, sink.close()).await;
        }
        *self.source.lock().await = None;
        Ok(())
    }

    async fn send_control(
        &self,
        message_type: &str,
        symbols: &[String],
        timeframe: Option<&str>,
    ) -> Result<()> {
        let mut body = Map::new();
        body.insert("type".into(), Value::String(message_type.into()));
        body.insert(
            "symbols".into(),
            Value::Array(
                symbols
                    .iter()
                    .map(|symbol| Value::String(symbol.clone()))
                    .collect(),
            ),
        );
        if let Some(timeframe) = timeframe {
            body.insert("tf".into(), Value::String(timeframe.into()));
        }
        let text = serde_json::to_string(&Value::Object(body))
            .map_err(|_| Rtx5Error::InvalidInput("could not encode feed control".into()))?;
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
                self.mark_disconnected();
                *guard = None;
                Err(Rtx5Error::WebSocketTransport)
            }
        }
    }

    fn mark_disconnected(&self) {
        self.connected.store(false, Ordering::Release);
    }
}

impl Rtx5Client {
    /// Build a live market-data feed client.
    ///
    /// Requires `market_data_base_url` and `broker_feed_token`, either on the
    /// client builder or on the returned feed builder.
    pub fn live_market_data(&self) -> FeedClientBuilder {
        FeedClientBuilder::new(self.clone())
    }
}

fn parse_feed_base(raw: &str) -> Result<Url> {
    let mut url = Url::parse(raw)?;
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

fn feed_url(base: &Url, path: &str, symbols: &[String], all_symbols: bool) -> Result<Url> {
    validate_feed_path(path)?;
    let mut url = base.clone();
    let scheme = match url.scheme() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        _ => return Err(Rtx5Error::InvalidInput("invalid feed endpoint".into())),
    };
    url.set_scheme(scheme)
        .map_err(|_| Rtx5Error::InvalidInput("invalid feed endpoint".into()))?;
    url.set_path(path);
    url.set_fragment(None);
    url.set_query(None);
    if all_symbols {
        url.query_pairs_mut().append_pair("all", "true");
    } else if !symbols.is_empty() {
        url.query_pairs_mut()
            .append_pair("symbols", &symbols.join(","));
    }
    Ok(url)
}

fn validate_feed_path(path: &str) -> Result<()> {
    if path.is_empty() || !path.starts_with('/') {
        return Err(Rtx5Error::InvalidInput(
            "feed path must start with /".into(),
        ));
    }
    if path.contains("://")
        || path
            .chars()
            .any(|c| c == '?' || c == '#' || c.is_whitespace())
    {
        return Err(Rtx5Error::InvalidInput(
            "feed path is not a valid URI".into(),
        ));
    }
    if path
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        return Err(Rtx5Error::InvalidInput(
            "feed path must not contain traversal segments".into(),
        ));
    }
    Ok(())
}

fn collect_symbols<I, S>(symbols: I) -> Result<Vec<String>>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let raw: Vec<String> = symbols.into_iter().map(Into::into).collect();
    normalize_symbols(&raw)
}

fn normalize_symbols(symbols: &[String]) -> Result<Vec<String>> {
    if symbols.is_empty() {
        return Err(Rtx5Error::InvalidInput("symbols is required".into()));
    }
    if symbols.len() > MAX_SYMBOLS {
        return Err(Rtx5Error::InvalidInput("too many symbols".into()));
    }
    let mut out = Vec::with_capacity(symbols.len());
    for symbol in symbols {
        let trimmed = symbol.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_SYMBOL_LEN {
            return Err(Rtx5Error::InvalidInput("symbol is required".into()));
        }
        if !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || SYMBOL_EXTRA_CHARS.contains(c))
        {
            return Err(Rtx5Error::InvalidInput(
                "symbol contains invalid characters".into(),
            ));
        }
        out.push(trimmed.to_ascii_uppercase());
    }
    Ok(out)
}

fn validate_timeframe(timeframe: &str) -> Result<()> {
    if TIMEFRAMES.contains(&timeframe) {
        return Ok(());
    }
    Err(Rtx5Error::InvalidInput(
        "timeframe must be one of: 1m 5m 15m 30m 1h 4h 1d".into(),
    ))
}

fn validate_broker_token(token: &str) -> Result<()> {
    if token.is_empty() {
        return Err(Rtx5Error::MissingToken);
    }
    if token.len() > MAX_BROKER_TOKEN_LEN {
        return Err(Rtx5Error::InvalidInput("broker token is too long".into()));
    }
    Ok(())
}

fn header_value(value: &str) -> Result<HeaderValue> {
    // `from_str` rejects controls and non-visible ASCII, so a malformed
    // credential cannot smuggle a second header.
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

    fn base() -> Url {
        Url::parse("https://bridge.example.com").unwrap()
    }

    #[test]
    fn feed_url_upgrades_scheme_and_encodes_symbols() {
        let symbols = normalize_symbols(&["eurusd".into(), " xauusd ".into()]).unwrap();
        let url = feed_url(&base(), FEED_PATH, &symbols, false).unwrap();
        assert_eq!(url.scheme(), "wss");
        assert_eq!(url.path(), "/ws/feed");
        assert_eq!(url.query(), Some("symbols=EURUSD%2CXAUUSD"));
    }

    #[test]
    fn feed_url_all_symbols_takes_precedence_over_empty_list() {
        let url = feed_url(&base(), FEED_PATH, &[], true).unwrap();
        assert_eq!(url.query(), Some("all=true"));
    }

    #[test]
    fn feed_url_never_inherits_a_query_from_the_base() {
        let mut dirty = base();
        dirty.set_query(Some("token=leaked"));
        let url = feed_url(&dirty, FEED_PATH, &[], true).unwrap();
        assert_eq!(url.query(), Some("all=true"));
        assert!(!url.as_str().contains("leaked"));
    }

    #[test]
    fn plaintext_base_stays_plaintext_for_loopback_development() {
        let local = Url::parse("http://127.0.0.1:8080").unwrap();
        let url = feed_url(&local, FEED_PATH, &[], true).unwrap();
        assert_eq!(url.scheme(), "ws");
    }

    #[test]
    fn symbols_are_trimmed_upper_cased_and_bounded() {
        assert_eq!(
            normalize_symbols(&["  btcusd ".into()]).unwrap(),
            vec!["BTCUSD".to_string()]
        );
        assert!(normalize_symbols(&[]).is_err());
        assert!(normalize_symbols(&["EUR USD".into()]).is_err());
        assert!(normalize_symbols(&["a".repeat(MAX_SYMBOL_LEN + 1)]).is_err());
    }

    #[test]
    fn symbol_punctuation_matches_the_cpp_sdk_set() {
        let symbols =
            normalize_symbols(&["us500.cash".into(), "btc-usd".into(), "x/y+z#1:2".into()])
                .unwrap();
        assert_eq!(symbols[0], "US500.CASH");
        assert_eq!(symbols[1], "BTC-USD");
        assert_eq!(symbols[2], "X/Y+Z#1:2");
    }

    #[test]
    fn timeframe_allowlist_matches_the_cpp_sdk() {
        for timeframe in TIMEFRAMES {
            assert!(validate_timeframe(timeframe).is_ok());
        }
        assert!(validate_timeframe("M1").is_err());
        assert!(validate_timeframe("2h").is_err());
        assert!(validate_timeframe("").is_err());
    }

    #[test]
    fn feed_path_rejects_traversal_and_embedded_query() {
        assert!(validate_feed_path("/ws/feed").is_ok());
        assert!(validate_feed_path("ws/feed").is_err());
        assert!(validate_feed_path("/ws/../admin").is_err());
        assert!(validate_feed_path("/ws/feed?token=x").is_err());
        assert!(validate_feed_path("https://evil.example/ws").is_err());
    }

    #[test]
    fn broker_token_is_bounded_and_required() {
        assert!(validate_broker_token("").is_err());
        assert!(validate_broker_token("t").is_ok());
        assert!(validate_broker_token(&"t".repeat(MAX_BROKER_TOKEN_LEN + 1)).is_err());
    }

    #[test]
    fn header_value_is_marked_sensitive_and_rejects_injection() {
        assert!(header_value("abc123").unwrap().is_sensitive());
        assert!(header_value("abc\r\nX-Evil: 1").is_err());
    }
}
