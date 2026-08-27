//! Cookie authentication and secure upgrade primitives for Manager WebSocket v1.
//!
//! This module intentionally owns a session separate from the SDK's Bearer
//! session. The cookie login body is a draft compatibility shape until the
//! server contract freezes it.

use crate::websocket_protocol::{
    DeliverySequenceTracker, ParsedServerMessage, ProtocolExpectation, SubscribeControl,
    UnsubscribeControl, WebSocketAccountStream, WebSocketConnectionState, WebSocketProtocolError,
    WebSocketProtocolErrorCode, WebSocketScope, WebSocketStreamItem,
};
use crate::{ManagerLoginRequest, Result, Rtx5Client, Rtx5Error};
use cookie::{Cookie, SameSite};
use futures_util::{SinkExt, StreamExt, future::BoxFuture};
use reqwest::header::{CACHE_CONTROL, COOKIE, HeaderMap, HeaderValue, ORIGIN, PRAGMA, SET_COOKIE};
use reqwest::{Client as HttpClient, StatusCode};
use serde::Serialize;
use std::collections::HashSet;
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, RwLock};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::{
    CloseFrame, WebSocketConfig, frame::coding::CloseCode,
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use url::Url;
use zeroize::Zeroizing;

const ACCESS_COOKIE: &str = "__Host-rtx5_manager_access";
const REFRESH_COOKIE: &str = "__Host-rtx5_manager_refresh";
const LOGIN_PATH: &str = "/api/v1/manager/auth/cookie/login";
const REFRESH_PATH: &str = "/api/v1/manager/auth/cookie/refresh";
const LOGOUT_PATH: &str = "/api/v1/manager/auth/cookie/logout";
const SOCKET_PATH: &str = "/manager/ws/v1";
const MAX_AUTH_BODY: usize = 1024;
const MAX_COOKIE_VALUE: usize = 8192;
pub(crate) const UPGRADE_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const PING_INTERVAL: Duration = Duration::from_secs(30);
pub(crate) const MAX_CLIENT_MESSAGE: usize = 64 * 1024;
pub(crate) const MAX_SERVER_MESSAGE: usize = 1024 * 1024;
const MAX_ACCESS_COOKIE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_REFRESH_COOKIE_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Bounded reconnect settings. Reconnect never bypasses reconciliation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSocketReconnectPolicy {
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for WebSocketReconnectPolicy {
    fn default() -> Self {
        Self {
            max_retries: 2,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(30),
        }
    }
}

impl WebSocketReconnectPolicy {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.max_retries > 0 && (self.max_delay.is_zero() || self.base_delay > self.max_delay) {
            return Err(Rtx5Error::InvalidInput(
                "invalid websocket reconnect policy".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn delay(&self, retry_number: u32) -> Duration {
        let factor = 1u32.checked_shl(retry_number.min(31)).unwrap_or(u32::MAX);
        self.base_delay.saturating_mul(factor).min(self.max_delay)
    }
}

pub struct WebSocketV1ClientBuilder {
    client: Rtx5Client,
    origin: Option<String>,
    reconnect_policy: WebSocketReconnectPolicy,
    insecure_loopback_requested: bool,
}

impl fmt::Debug for WebSocketV1ClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSocketV1ClientBuilder")
            .field("origin", &self.origin)
            .field("reconnect_policy", &self.reconnect_policy)
            .field("credentials", &"<redacted>")
            .finish()
    }
}

impl WebSocketV1ClientBuilder {
    pub(crate) fn new(client: Rtx5Client) -> Self {
        Self {
            client,
            origin: None,
            reconnect_policy: WebSocketReconnectPolicy::default(),
            insecure_loopback_requested: false,
        }
    }

    pub fn origin(mut self, origin: impl Into<String>) -> Self {
        self.origin = Some(origin.into());
        self
    }

    pub fn reconnect_policy(mut self, policy: WebSocketReconnectPolicy) -> Self {
        self.reconnect_policy = policy;
        self
    }

    /// Retained for API compatibility; the strict v1 transport never enables
    /// plaintext HTTP or WebSocket connections, including on loopback.
    pub fn allow_insecure_loopback(mut self, allow: bool) -> Self {
        self.insecure_loopback_requested = allow;
        self
    }

    pub async fn connect(self) -> Result<WebSocketV1Client> {
        self.reconnect_policy.validate()?;
        if self.insecure_loopback_requested {
            return Err(Rtx5Error::InvalidInput(
                "websocket v1 requires HTTPS and WSS".into(),
            ));
        }
        let origin = validate_origin(
            self.origin
                .as_deref()
                .ok_or(Rtx5Error::MissingConfig("websocket_origin"))?,
        )?;
        let socket_url = socket_url(&self.client.inner.base_url)?;
        let auth_origin = auth_origin(&self.client.inner.base_url)?;
        let http = HttpClient::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(Rtx5Error::from)?;
        let result = WebSocketV1Client {
            inner: std::sync::Arc::new(WebSocketV1Inner {
                source: self.client,
                http,
                auth_origin,
                socket_url,
                origin,
                cookies: RwLock::new(None),
                refresh_lock: Mutex::new(()),
                reconnect_policy: self.reconnect_policy,
            }),
        };
        result.cookie_login().await?;
        Ok(result)
    }
}

#[derive(Clone)]
pub struct WebSocketV1Client {
    pub(crate) inner: std::sync::Arc<WebSocketV1Inner>,
}

pub struct WebSocketSubscription {
    stream: Option<WebSocketStream<MaybeTlsStream<TcpStream>>>,
    client: WebSocketV1Client,
    scope: WebSocketScope,
    broker_id: Option<String>,
    subscription_id: Option<String>,
    generation: Option<String>,
    reconciliation_confirmed: bool,
    sequence: DeliverySequenceTracker,
    retries: u32,
    refreshed: bool,
    reconnect_required: bool,
    reconnected_notice_pending: bool,
    last_ping: tokio::time::Instant,
    last_read: tokio::time::Instant,
    terminal: bool,
}

impl fmt::Debug for WebSocketSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSocketSubscription")
            .field("scope_kind", &scope_kind(&self.scope))
            .field("connection", &"<redacted>")
            .finish()
    }
}

impl fmt::Debug for WebSocketV1Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSocketV1Client")
            .field("origin", &self.inner.origin)
            .field("session", &"<redacted>")
            .finish()
    }
}

pub(crate) struct WebSocketV1Inner {
    source: Rtx5Client,
    http: HttpClient,
    auth_origin: Url,
    socket_url: Url,
    origin: String,
    cookies: RwLock<Option<CookiePair>>,
    refresh_lock: Mutex<()>,
    pub(crate) reconnect_policy: WebSocketReconnectPolicy,
}

struct CookiePair {
    access: Zeroizing<String>,
    refresh: Zeroizing<String>,
}

#[derive(Clone, Copy)]
enum AuthCookieExpectation {
    Replacement,
    Clearing,
}

impl fmt::Debug for CookiePair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CookiePair")
            .field("access", &"<redacted>")
            .field("refresh", &"<redacted>")
            .finish()
    }
}

/// Deliberately isolated draft request shape. `broker_id` is not sent until the
/// cookie endpoint contract explicitly adopts it.
#[derive(Serialize)]
struct CookieLoginDraft<'a> {
    user: &'a str,
    password: &'a str,
    server: &'a str,
}

impl Rtx5Client {
    pub fn websocket_v1(&self) -> WebSocketV1ClientBuilder {
        WebSocketV1ClientBuilder::new(self.clone())
    }
}

impl WebSocketV1Client {
    pub(crate) async fn cookie_login(&self) -> Result<()> {
        *self.inner.cookies.write().await = None;
        let login: ManagerLoginRequest = self.inner.source.manager_login_request()?;
        let body = CookieLoginDraft {
            user: &login.user,
            password: &login.password,
            server: &login.server,
        };
        let response = self
            .inner
            .http
            .post(root_url(&self.inner.auth_origin, LOGIN_PATH))
            .json(&body)
            .send()
            .await
            .map_err(Rtx5Error::from)?;
        let pair = validate_auth_response(response, AuthCookieExpectation::Replacement).await?;
        *self.inner.cookies.write().await = pair;
        Ok(())
    }

    pub(crate) async fn cookie_refresh(&self) -> Result<()> {
        let _guard = self.inner.refresh_lock.lock().await;
        let refresh = {
            let cookies = self.inner.cookies.read().await;
            cookies
                .as_ref()
                .map(|pair| pair.refresh.to_string())
                .ok_or(Rtx5Error::AuthenticationExpired)?
        };
        let response = self
            .inner
            .http
            .post(root_url(&self.inner.auth_origin, REFRESH_PATH))
            .header(COOKIE, cookie_header(REFRESH_COOKIE, &refresh)?)
            .send()
            .await;
        let pair = match response {
            Ok(response) => {
                validate_auth_response(response, AuthCookieExpectation::Replacement).await
            }
            Err(error) => Err(Rtx5Error::from(error)),
        };
        match pair {
            Ok(pair) => {
                *self.inner.cookies.write().await = pair;
                Ok(())
            }
            Err(_) => {
                *self.inner.cookies.write().await = None;
                Err(Rtx5Error::AuthenticationExpired)
            }
        }
    }

    pub async fn logout(self) -> Result<()> {
        let pair = self.inner.cookies.write().await.take();
        let Some(pair) = pair else { return Ok(()) };
        let header = both_cookie_header(&pair)?;
        let response = self
            .inner
            .http
            .post(root_url(&self.inner.auth_origin, LOGOUT_PATH))
            .header(COOKIE, header)
            .send()
            .await
            .map_err(Rtx5Error::from)?;
        validate_auth_response(response, AuthCookieExpectation::Clearing)
            .await
            .map(|_| ())
    }

    pub async fn subscribe_positions(&self, account_login: i64) -> Result<WebSocketSubscription> {
        self.subscribe(
            WebSocketScope::account(WebSocketAccountStream::Positions, account_login)
                .map_err(protocol_input)?,
        )
        .await
    }

    pub async fn subscribe_deals(&self, account_login: i64) -> Result<WebSocketSubscription> {
        self.subscribe(
            WebSocketScope::account(WebSocketAccountStream::Deals, account_login)
                .map_err(protocol_input)?,
        )
        .await
    }

    pub async fn subscribe_account(&self, account_login: i64) -> Result<WebSocketSubscription> {
        self.subscribe(
            WebSocketScope::account(WebSocketAccountStream::Account, account_login)
                .map_err(protocol_input)?,
        )
        .await
    }

    pub async fn subscribe_ticks<I, S>(&self, symbols: I) -> Result<WebSocketSubscription>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.subscribe(WebSocketScope::ticks(symbols).map_err(protocol_input)?)
            .await
    }

    async fn subscribe(&self, scope: WebSocketScope) -> Result<WebSocketSubscription> {
        let connector = RustlsConnector;
        let mut refreshed = false;
        let mut retries = 0;
        let mut stream = loop {
            let request = self.handshake_request().await?;
            match connector.connect(request).await {
                Ok(stream) => break stream,
                Err(Rtx5Error::AuthenticationExpired) if !refreshed => {
                    refreshed = true;
                    self.cookie_refresh().await?;
                }
                Err(error) if retries < self.inner.reconnect_policy.max_retries => {
                    let delay = self.inner.reconnect_policy.delay(retries);
                    retries += 1;
                    tokio::time::sleep(delay).await;
                    let _ = error;
                }
                Err(error) => return Err(error),
            }
        };
        let control = SubscribeControl::new(&scope, None).map_err(protocol_input)?;
        let bytes = serde_json::to_vec(&control)
            .map_err(|_| protocol_input(WebSocketProtocolErrorCode::InvalidEnvelope))?;
        if bytes.len() > MAX_CLIENT_MESSAGE {
            return Err(protocol_input(WebSocketProtocolErrorCode::MessageTooLarge));
        }
        tokio::time::timeout(
            WRITE_TIMEOUT,
            stream.send(Message::Text(
                String::from_utf8(bytes)
                    .map_err(|_| protocol_input(WebSocketProtocolErrorCode::InvalidEnvelope))?
                    .into(),
            )),
        )
        .await
        .map_err(|_| Rtx5Error::InvalidInput("websocket write timed out".into()))?
        .map_err(|_| Rtx5Error::InvalidInput("websocket write failed".into()))?;
        Ok(WebSocketSubscription {
            stream: Some(stream),
            client: self.clone(),
            scope,
            broker_id: self.inner.source.inner.broker_id.clone(),
            subscription_id: None,
            generation: None,
            reconciliation_confirmed: false,
            sequence: DeliverySequenceTracker::default(),
            retries: 0,
            refreshed: false,
            reconnect_required: false,
            reconnected_notice_pending: false,
            last_ping: tokio::time::Instant::now(),
            last_read: tokio::time::Instant::now(),
            terminal: false,
        })
    }

    pub(crate) async fn handshake_request(
        &self,
    ) -> Result<tokio_tungstenite::tungstenite::http::Request<()>> {
        let access = {
            let cookies = self.inner.cookies.read().await;
            cookies
                .as_ref()
                .map(|pair| pair.access.to_string())
                .ok_or(Rtx5Error::AuthenticationExpired)?
        };
        build_handshake_request(&self.inner.socket_url, &self.inner.origin, &access)
    }
}

impl WebSocketSubscription {
    pub fn scope(&self) -> &WebSocketScope {
        &self.scope
    }

    /// Confirms that the caller installed a fresh REST snapshot for the current
    /// connection generation. No delivery event is authoritative before this
    /// explicit, same-generation acknowledgement.
    pub fn confirm_reconciliation(&mut self, connection_generation: &str) -> Result<()> {
        if self.generation.as_deref() != Some(connection_generation)
            || self.subscription_id.is_none()
        {
            return Err(protocol_input(WebSocketProtocolErrorCode::InvalidEnvelope));
        }
        self.reconciliation_confirmed = true;
        Ok(())
    }

    pub async fn recv(&mut self) -> Option<WebSocketStreamItem> {
        if self.terminal {
            return None;
        }
        if self.reconnect_required && !self.reconnect().await {
            self.terminal = true;
            return Some(WebSocketStreamItem::Connection(
                WebSocketConnectionState::Disconnected,
            ));
        } else if self.reconnected_notice_pending {
            self.reconnected_notice_pending = false;
            return Some(WebSocketStreamItem::Connection(
                WebSocketConnectionState::Reconnected,
            ));
        }
        loop {
            let ping_due = self.last_ping + PING_INTERVAL;
            let read_due = self.last_read + READ_TIMEOUT;
            let deadline = ping_due.min(read_due);
            let stream = self.stream.as_mut()?;
            let message = match tokio::time::timeout_at(deadline, stream.next()).await {
                Ok(Some(Ok(message))) => {
                    self.last_read = tokio::time::Instant::now();
                    message
                }
                Ok(_) => {
                    self.reconnect_required = true;
                    return Some(WebSocketStreamItem::Connection(
                        WebSocketConnectionState::Disconnected,
                    ));
                }
                Err(_) if tokio::time::Instant::now() >= read_due => {
                    self.reconnect_required = true;
                    return Some(WebSocketStreamItem::ProtocolError(WebSocketProtocolError {
                        code: WebSocketProtocolErrorCode::HeartbeatTimeout,
                        retryable: true,
                        reconcile_required: true,
                        subscription_id: self.subscription_id.clone(),
                    }));
                }
                Err(_) => {
                    if !matches!(
                        tokio::time::timeout(
                            WRITE_TIMEOUT,
                            stream.send(Message::Ping(Vec::new().into()))
                        )
                        .await,
                        Ok(Ok(()))
                    ) {
                        self.reconnect_required = true;
                        return Some(WebSocketStreamItem::ProtocolError(WebSocketProtocolError {
                            code: WebSocketProtocolErrorCode::HeartbeatTimeout,
                            retryable: true,
                            reconcile_required: true,
                            subscription_id: self.subscription_id.clone(),
                        }));
                    }
                    self.last_ping = tokio::time::Instant::now();
                    continue;
                }
            };
            match message {
                Message::Text(text) => {
                    let expected = ProtocolExpectation {
                        scope: &self.scope,
                        subscription_id: self.subscription_id.as_deref(),
                        connection_generation: self.generation.as_deref(),
                        broker_id: self.broker_id.as_deref(),
                    };
                    match crate::websocket_protocol::parse_server_message(&text, expected) {
                        Ok(ParsedServerMessage::Ack(ack)) if self.subscription_id.is_none() => {
                            self.subscription_id = Some(ack.subscription_id.clone());
                            self.generation = Some(ack.connection_generation.clone());
                            self.sequence.reset(&ack.connection_generation);
                            return Some(WebSocketStreamItem::SubscriptionAck(ack));
                        }
                        Ok(ParsedServerMessage::Reconcile(reconcile))
                            if self.subscription_id.is_some() =>
                        {
                            self.reconciliation_confirmed = false;
                            return Some(WebSocketStreamItem::ReconcileRequired(reconcile));
                        }
                        Ok(ParsedServerMessage::Event(event)) if self.reconciliation_confirmed => {
                            if self
                                .sequence
                                .observe(&event.connection_generation, event.delivery_sequence)
                                .is_ok()
                            {
                                return Some(WebSocketStreamItem::Event(event));
                            }
                            return Some(
                                self.protocol_error(WebSocketProtocolErrorCode::SequenceViolation),
                            );
                        }
                        Ok(ParsedServerMessage::Error(error)) => {
                            return Some(WebSocketStreamItem::ProtocolError(error));
                        }
                        Ok(ParsedServerMessage::Unsubscribed { .. }) => {
                            self.terminal = true;
                            return Some(WebSocketStreamItem::Connection(
                                WebSocketConnectionState::Closed,
                            ));
                        }
                        _ => {
                            return Some(
                                self.protocol_error(WebSocketProtocolErrorCode::InvalidEnvelope),
                            );
                        }
                    }
                }
                Message::Ping(payload) => {
                    if tokio::time::timeout(WRITE_TIMEOUT, stream.send(Message::Pong(payload)))
                        .await
                        .is_err()
                    {
                        self.terminal = true;
                        return Some(WebSocketStreamItem::Connection(
                            WebSocketConnectionState::Disconnected,
                        ));
                    }
                }
                Message::Pong(_) => continue,
                Message::Close(_) => {
                    self.reconnect_required = true;
                    return Some(WebSocketStreamItem::Connection(
                        WebSocketConnectionState::Disconnected,
                    ));
                }
                Message::Binary(_) | Message::Frame(_) => {
                    return Some(self.protocol_error(WebSocketProtocolErrorCode::InvalidFrame));
                }
            }
        }
    }

    pub async fn unsubscribe(mut self) -> Result<()> {
        let Some(mut stream) = self.stream.take() else {
            return Ok(());
        };
        if let Some(subscription_id) = self.subscription_id.take() {
            let control =
                UnsubscribeControl::new(subscription_id.clone(), None).map_err(protocol_input)?;
            let text = serde_json::to_string(&control)
                .map_err(|_| protocol_input(WebSocketProtocolErrorCode::InvalidEnvelope))?;
            tokio::time::timeout(WRITE_TIMEOUT, stream.send(Message::Text(text.into())))
                .await
                .map_err(|_| Rtx5Error::InvalidInput("websocket write timed out".into()))?
                .map_err(|_| Rtx5Error::InvalidInput("websocket write failed".into()))?;
            let acknowledged = tokio::time::timeout(CLOSE_TIMEOUT, async {
                loop {
                    match stream.next().await {
                        Some(Ok(Message::Text(text))) => {
                            let expected = ProtocolExpectation {
                                scope: &self.scope,
                                subscription_id: Some(&subscription_id),
                                connection_generation: self.generation.as_deref(),
                                broker_id: self.broker_id.as_deref(),
                            };
                            if matches!(
                                crate::websocket_protocol::parse_server_message(&text, expected),
                                Ok(ParsedServerMessage::Unsubscribed { .. })
                            ) {
                                return true;
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            if !matches!(
                                tokio::time::timeout(
                                    WRITE_TIMEOUT,
                                    stream.send(Message::Pong(payload))
                                )
                                .await,
                                Ok(Ok(()))
                            ) {
                                return false;
                            }
                        }
                        Some(Ok(Message::Pong(_))) => {}
                        _ => return false,
                    }
                }
            })
            .await
            .unwrap_or(false);
            if !acknowledged {
                return Err(protocol_input(WebSocketProtocolErrorCode::InvalidEnvelope));
            }
        }
        let close = Message::Close(Some(CloseFrame {
            code: CloseCode::Normal,
            reason: "".into(),
        }));
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, stream.send(close)).await;
        Ok(())
    }

    fn protocol_error(&mut self, code: WebSocketProtocolErrorCode) -> WebSocketStreamItem {
        self.reconciliation_confirmed = false;
        self.reconnect_required = true;
        WebSocketStreamItem::ProtocolError(WebSocketProtocolError {
            code,
            retryable: false,
            reconcile_required: true,
            subscription_id: self.subscription_id.clone(),
        })
    }

    async fn reconnect(&mut self) -> bool {
        let connector = RustlsConnector;
        while self.retries < self.client.inner.reconnect_policy.max_retries {
            let delay = self.client.inner.reconnect_policy.delay(self.retries);
            self.retries += 1;
            tokio::time::sleep(delay).await;
            let request = match self.client.handshake_request().await {
                Ok(request) => request,
                Err(Rtx5Error::AuthenticationExpired) if !self.refreshed => {
                    self.refreshed = true;
                    if self.client.cookie_refresh().await.is_ok() {
                        continue;
                    }
                    return false;
                }
                Err(_) => continue,
            };
            let mut stream = match connector.connect(request).await {
                Ok(stream) => stream,
                Err(Rtx5Error::AuthenticationExpired) if !self.refreshed => {
                    self.refreshed = true;
                    if self.client.cookie_refresh().await.is_ok() {
                        continue;
                    }
                    return false;
                }
                Err(_) => continue,
            };
            let control = match SubscribeControl::new(&self.scope, None) {
                Ok(control) => control,
                Err(_) => return false,
            };
            let bytes = match serde_json::to_vec(&control) {
                Ok(bytes) if bytes.len() <= MAX_CLIENT_MESSAGE => bytes,
                _ => return false,
            };
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => return false,
            };
            if !matches!(
                tokio::time::timeout(WRITE_TIMEOUT, stream.send(Message::Text(text.into()))).await,
                Ok(Ok(()))
            ) {
                continue;
            }
            self.stream = Some(stream);
            self.subscription_id = None;
            self.generation = None;
            self.reconciliation_confirmed = false;
            self.sequence = DeliverySequenceTracker::default();
            self.reconnect_required = false;
            self.reconnected_notice_pending = true;
            self.last_ping = tokio::time::Instant::now();
            self.last_read = tokio::time::Instant::now();
            return true;
        }
        false
    }
}

impl Drop for WebSocketSubscription {
    fn drop(&mut self) {
        if let Some(stream) = self.stream.as_mut() {
            let _ = stream.start_send_unpin(Message::Close(Some(CloseFrame {
                code: CloseCode::Normal,
                reason: "".into(),
            })));
        }
    }
}

fn scope_kind(scope: &WebSocketScope) -> &'static str {
    match scope {
        WebSocketScope::Account { .. } => "account",
        WebSocketScope::Ticks { .. } => "ticks",
    }
}

fn protocol_input(code: WebSocketProtocolErrorCode) -> Rtx5Error {
    Rtx5Error::InvalidInput(format!("websocket protocol error: {code:?}"))
}

fn validate_origin(raw: &str) -> Result<String> {
    if raw.eq_ignore_ascii_case("null") || raw.contains('*') {
        return Err(Rtx5Error::InvalidInput("invalid websocket Origin".into()));
    }
    let parsed =
        Url::parse(raw).map_err(|_| Rtx5Error::InvalidInput("invalid websocket Origin".into()))?;
    if parsed.scheme() != "https"
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.path() != "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(Rtx5Error::InvalidInput("invalid websocket Origin".into()));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| Rtx5Error::InvalidInput("invalid websocket Origin".into()))?;
    let mut canonical = format!("https://{host}");
    if let Some(port) = parsed.port()
        && port != 443
    {
        canonical.push_str(&format!(":{port}"));
    }
    Ok(canonical)
}

fn auth_origin(base: &Url) -> Result<Url> {
    if base.scheme() != "https"
        || base.host().is_none()
        || !base.username().is_empty()
        || base.password().is_some()
    {
        return Err(Rtx5Error::InvalidInput(
            "websocket v1 requires an HTTPS base origin".into(),
        ));
    }
    let mut value = base.clone();
    value.set_path("/");
    value.set_query(None);
    value.set_fragment(None);
    Ok(value)
}

fn socket_url(base: &Url) -> Result<Url> {
    let mut value = auth_origin(base)?;
    value
        .set_scheme("wss")
        .map_err(|_| Rtx5Error::InvalidInput("invalid websocket endpoint".into()))?;
    value.set_path(SOCKET_PATH);
    Ok(value)
}

fn root_url(origin: &Url, path: &str) -> Url {
    let mut url = origin.clone();
    url.set_path(path);
    url.set_query(None);
    url.set_fragment(None);
    url
}

fn cookie_header(name: &str, value: &str) -> Result<HeaderValue> {
    if value.is_empty() || value.len() > MAX_COOKIE_VALUE || value.contains(['\r', '\n', ';']) {
        return Err(Rtx5Error::AuthenticationExpired);
    }
    let mut header = HeaderValue::from_str(&format!("{name}={value}"))
        .map_err(|_| Rtx5Error::AuthenticationExpired)?;
    header.set_sensitive(true);
    Ok(header)
}

fn both_cookie_header(pair: &CookiePair) -> Result<HeaderValue> {
    let access = cookie_header(ACCESS_COOKIE, &pair.access)?;
    let refresh = cookie_header(REFRESH_COOKIE, &pair.refresh)?;
    let mut combined = HeaderValue::from_str(&format!(
        "{}; {}",
        access
            .to_str()
            .map_err(|_| Rtx5Error::AuthenticationExpired)?,
        refresh
            .to_str()
            .map_err(|_| Rtx5Error::AuthenticationExpired)?
    ))
    .map_err(|_| Rtx5Error::AuthenticationExpired)?;
    combined.set_sensitive(true);
    Ok(combined)
}

async fn validate_auth_response(
    mut response: reqwest::Response,
    expectation: AuthCookieExpectation,
) -> Result<Option<CookiePair>> {
    if response.status() != StatusCode::OK && response.status() != StatusCode::NO_CONTENT {
        return Err(if response.status() == StatusCode::UNAUTHORIZED {
            Rtx5Error::AuthenticationExpired
        } else {
            Rtx5Error::Api {
                status: response.status(),
                body: String::new(),
            }
        });
    }
    require_no_store(response.headers())?;
    let pair = match expectation {
        AuthCookieExpectation::Replacement => Some(parse_cookie_pair(response.headers())?),
        AuthCookieExpectation::Clearing => {
            validate_clearing_cookie_pair(response.headers())?;
            None
        }
    };
    let length = response.content_length();
    if length.is_some_and(|n| n > MAX_AUTH_BODY as u64) {
        return Err(Rtx5Error::ResponseTooLarge {
            limit: MAX_AUTH_BODY,
            content_length: length,
        });
    }
    let mut bytes = Vec::with_capacity(length.unwrap_or(0).min(MAX_AUTH_BODY as u64) as usize);
    while let Some(chunk) = response.chunk().await.map_err(Rtx5Error::from)? {
        if bytes.len().saturating_add(chunk.len()) > MAX_AUTH_BODY {
            return Err(Rtx5Error::ResponseTooLarge {
                limit: MAX_AUTH_BODY,
                content_length: length,
            });
        }
        bytes.extend_from_slice(&chunk);
    }
    if !bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(Rtx5Error::ResponseSchema {
            model: "empty cookie-auth response",
            source: serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_err_or_empty(),
        });
    }
    Ok(pair)
}

trait JsonErrorFallback {
    fn unwrap_err_or_empty(self) -> serde_json::Error;
}

impl JsonErrorFallback for std::result::Result<serde_json::Value, serde_json::Error> {
    fn unwrap_err_or_empty(self) -> serde_json::Error {
        match self {
            Err(error) => error,
            Ok(_) => {
                serde_json::from_str::<serde_json::Value>("").expect_err("empty JSON is invalid")
            }
        }
    }
}

fn require_no_store(headers: &HeaderMap) -> Result<()> {
    let cache = headers.get(CACHE_CONTROL).and_then(|v| v.to_str().ok());
    let pragma = headers.get(PRAGMA).and_then(|v| v.to_str().ok());
    if cache != Some("no-store") || pragma != Some("no-cache") {
        return Err(Rtx5Error::InvalidInput(
            "invalid cookie-auth cache policy".into(),
        ));
    }
    Ok(())
}

fn parse_cookie_pair(headers: &HeaderMap) -> Result<CookiePair> {
    let mut access = None;
    let mut refresh = None;
    for raw in headers.get_all(SET_COOKIE) {
        let raw = raw.to_str().map_err(|_| Rtx5Error::AuthenticationExpired)?;
        if raw.contains(['\r', '\n']) {
            return Err(Rtx5Error::AuthenticationExpired);
        }
        validate_cookie_attributes(raw, false)?;
        let parsed = Cookie::parse(raw.to_owned()).map_err(|_| Rtx5Error::AuthenticationExpired)?;
        let target = match parsed.name() {
            ACCESS_COOKIE => {
                validate_replacement_cookie(&parsed, MAX_ACCESS_COOKIE_TTL)?;
                &mut access
            }
            REFRESH_COOKIE => {
                validate_replacement_cookie(&parsed, MAX_REFRESH_COOKIE_TTL)?;
                &mut refresh
            }
            _ => return Err(Rtx5Error::AuthenticationExpired),
        };
        if target.is_some() {
            return Err(Rtx5Error::AuthenticationExpired);
        }
        *target = Some(Zeroizing::new(parsed.value().to_owned()));
    }
    Ok(CookiePair {
        access: access.ok_or(Rtx5Error::AuthenticationExpired)?,
        refresh: refresh.ok_or(Rtx5Error::AuthenticationExpired)?,
    })
}

fn validate_replacement_cookie(cookie: &Cookie<'_>, max_ttl: Duration) -> Result<()> {
    if cookie.value().is_empty()
        || cookie.value().len() > MAX_COOKIE_VALUE
        || !cookie.secure().unwrap_or(false)
        || !cookie.http_only().unwrap_or(false)
        || cookie.same_site() != Some(SameSite::Strict)
        || cookie.path() != Some("/")
        || cookie.domain().is_some()
    {
        return Err(Rtx5Error::AuthenticationExpired);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let mut lifetime_present = false;
    if let Some(age) = cookie.max_age() {
        lifetime_present = true;
        if age.is_negative() || age.is_zero() || age.whole_seconds() > max_ttl.as_secs() as i64 {
            return Err(Rtx5Error::AuthenticationExpired);
        }
    }
    if let Some(expires) = cookie.expires_datetime() {
        lifetime_present = true;
        let remaining = expires.unix_timestamp().saturating_sub(now);
        if remaining <= 0 || remaining > max_ttl.as_secs() as i64 {
            return Err(Rtx5Error::AuthenticationExpired);
        }
    }
    if !lifetime_present {
        return Err(Rtx5Error::AuthenticationExpired);
    }
    Ok(())
}

fn validate_clearing_cookie_pair(headers: &HeaderMap) -> Result<()> {
    let mut names = HashSet::new();
    for raw in headers.get_all(SET_COOKIE) {
        let raw = raw.to_str().map_err(|_| Rtx5Error::AuthenticationExpired)?;
        if raw.contains(['\r', '\n']) {
            return Err(Rtx5Error::AuthenticationExpired);
        }
        validate_cookie_attributes(raw, true)?;
        let cookie = Cookie::parse(raw.to_owned()).map_err(|_| Rtx5Error::AuthenticationExpired)?;
        if !matches!(cookie.name(), ACCESS_COOKIE | REFRESH_COOKIE)
            || !names.insert(cookie.name().to_owned())
            || !cookie.secure().unwrap_or(false)
            || !cookie.http_only().unwrap_or(false)
            || cookie.same_site() != Some(SameSite::Strict)
            || cookie.path() != Some("/")
            || cookie.domain().is_some()
            || cookie.max_age().is_none_or(|age| !age.is_zero())
        {
            return Err(Rtx5Error::AuthenticationExpired);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        if cookie
            .expires_datetime()
            .is_none_or(|expires| expires.unix_timestamp() >= now)
        {
            return Err(Rtx5Error::AuthenticationExpired);
        }
    }
    if names.len() != 2 || !names.contains(ACCESS_COOKIE) || !names.contains(REFRESH_COOKIE) {
        return Err(Rtx5Error::AuthenticationExpired);
    }
    Ok(())
}

fn validate_cookie_attributes(raw: &str, clearing: bool) -> Result<()> {
    let mut attributes = HashSet::new();
    for part in raw.split(';').skip(1) {
        let name = part
            .trim()
            .split_once('=')
            .map_or(part.trim(), |(name, _)| name)
            .to_ascii_lowercase();
        if !matches!(
            name.as_str(),
            "secure" | "httponly" | "samesite" | "path" | "max-age" | "expires"
        ) || !attributes.insert(name)
        {
            return Err(Rtx5Error::AuthenticationExpired);
        }
    }
    for required in ["secure", "httponly", "samesite", "path"] {
        if !attributes.contains(required) {
            return Err(Rtx5Error::AuthenticationExpired);
        }
    }
    if clearing {
        if !attributes.contains("max-age") || !attributes.contains("expires") {
            return Err(Rtx5Error::AuthenticationExpired);
        }
    } else if !attributes.contains("max-age") && !attributes.contains("expires") {
        return Err(Rtx5Error::AuthenticationExpired);
    }
    Ok(())
}

fn build_handshake_request(
    socket_url: &Url,
    origin: &str,
    access: &str,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>> {
    if socket_url.scheme() != "wss"
        || socket_url.path() != SOCKET_PATH
        || socket_url.query().is_some()
    {
        return Err(Rtx5Error::InvalidInput("invalid websocket endpoint".into()));
    }
    let mut request = socket_url
        .as_str()
        .into_client_request()
        .map_err(|_| Rtx5Error::InvalidInput("invalid websocket endpoint".into()))?;
    request.headers_mut().insert(
        ORIGIN,
        HeaderValue::from_str(origin)
            .map_err(|_| Rtx5Error::InvalidInput("invalid websocket Origin".into()))?,
    );
    request
        .headers_mut()
        .insert(COOKIE, cookie_header(ACCESS_COOKIE, access)?);
    Ok(request)
}

pub(crate) fn websocket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_SERVER_MESSAGE))
        .max_frame_size(Some(MAX_SERVER_MESSAGE))
        .accept_unmasked_frames(false)
}

pub(crate) trait WebSocketConnector: Send + Sync {
    type Io: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static;
    fn connect<'a>(
        &'a self,
        request: tokio_tungstenite::tungstenite::http::Request<()>,
    ) -> BoxFuture<'a, Result<WebSocketStream<Self::Io>>>;
}

pub(crate) struct RustlsConnector;

impl WebSocketConnector for RustlsConnector {
    type Io = MaybeTlsStream<TcpStream>;

    fn connect<'a>(
        &'a self,
        request: tokio_tungstenite::tungstenite::http::Request<()>,
    ) -> BoxFuture<'a, Result<WebSocketStream<Self::Io>>> {
        Box::pin(async move {
            let (stream, response) = tokio::time::timeout(
                UPGRADE_TIMEOUT,
                tokio_tungstenite::connect_async_tls_with_config(
                    request,
                    Some(websocket_config()),
                    false,
                    None,
                ),
            )
            .await
            .map_err(|_| Rtx5Error::InvalidInput("websocket upgrade timed out".into()))?
            .map_err(|error| match error {
                tokio_tungstenite::tungstenite::Error::Http(response)
                    if response.status()
                        == tokio_tungstenite::tungstenite::http::StatusCode::UNAUTHORIZED =>
                {
                    Rtx5Error::AuthenticationExpired
                }
                _ => Rtx5Error::InvalidInput("websocket upgrade failed".into()),
            })?;
            if response.status()
                != tokio_tungstenite::tungstenite::http::StatusCode::SWITCHING_PROTOCOLS
            {
                return Err(Rtx5Error::InvalidInput("websocket upgrade rejected".into()));
            }
            Ok(stream)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn origin_and_socket_are_canonical_and_query_free() {
        assert_eq!(
            validate_origin("https://EXAMPLE.com:443/").unwrap(),
            "https://example.com"
        );
        let socket =
            socket_url(&Url::parse("https://example.com/api/prefix?x=1").unwrap()).unwrap();
        assert_eq!(socket.as_str(), "wss://example.com/manager/ws/v1");
        for invalid in [
            "http://example.com",
            "https://example.com/x",
            "https://u:p@example.com",
            "https://example.com/?x=1",
            "null",
            "*",
        ] {
            assert!(validate_origin(invalid).is_err(), "accepted {invalid}");
        }
    }

    #[test]
    fn cookie_pair_requires_exact_secure_contract() {
        let mut headers = HeaderMap::new();
        headers.append(SET_COOKIE, HeaderValue::from_static("__Host-rtx5_manager_access=access-secret; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=60"));
        headers.append(SET_COOKIE, HeaderValue::from_static("__Host-rtx5_manager_refresh=refresh-secret; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=120"));
        let pair = parse_cookie_pair(&headers).unwrap();
        let rendered = format!("{pair:?}");
        assert!(!rendered.contains("access-secret"));
        assert!(!rendered.contains("refresh-secret"));
        headers.append(SET_COOKIE, HeaderValue::from_static("__Host-rtx5_manager_access=duplicate; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=60"));
        assert!(parse_cookie_pair(&headers).is_err());
    }

    #[test]
    fn handshake_has_only_origin_and_access_cookie_credentials() {
        let request = build_handshake_request(
            &Url::parse("wss://example.com/manager/ws/v1").unwrap(),
            "https://auj.example",
            "access-secret",
        )
        .unwrap();
        assert_eq!(request.uri().to_string(), "wss://example.com/manager/ws/v1");
        assert_eq!(request.headers()[ORIGIN], "https://auj.example");
        assert_eq!(
            request.headers()[COOKIE],
            "__Host-rtx5_manager_access=access-secret"
        );
        assert!(request.headers().get("authorization").is_none());
        assert!(request.headers().get("sec-websocket-extensions").is_none());
    }

    #[test]
    fn reconnect_policy_is_bounded_and_saturating() {
        let policy = WebSocketReconnectPolicy::default();
        assert_eq!(policy.delay(0), Duration::from_millis(100));
        assert_eq!(policy.delay(31), Duration::from_secs(30));
        assert!(
            WebSocketReconnectPolicy {
                max_retries: 1,
                base_delay: Duration::from_secs(2),
                max_delay: Duration::from_secs(1)
            }
            .validate()
            .is_err()
        );
    }
}
