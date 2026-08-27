use crate::error::{Result, Rtx5Error};
use crate::types::{IdempotencyStatus, IdempotentResponse, ManagerLoginRequest};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, RETRY_AFTER};
use reqwest::{Client as HttpClient, Method, StatusCode};
use serde_json::{Map, Value, json};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::{Mutex, RwLock};
use url::{Host, Url};
use zeroize::{Zeroize, Zeroizing};

/// Default overall request timeout for the built-in client. A hung backend must
/// not block the caller indefinitely (deploy-sdk-16).
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Default TCP/TLS connect timeout for the built-in client (deploy-sdk-16).
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const DEFAULT_LOGIN_EXPIRY_HINT: Duration = Duration::from_secs(3600);

/// Bounded retry settings for operations explicitly classified as safe reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 2,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(30),
        }
    }
}

#[derive(Clone)]
pub struct Rtx5Client {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) http: HttpClient,
    pub(crate) base_url: Url,
    /// Bridge/market-data origin for the live feed. Separate from `base_url`:
    /// the manager session is never sent to the feed, and the feed token is
    /// never sent to the manager.
    #[cfg_attr(not(feature = "feed"), allow(dead_code))]
    pub(crate) market_data_base_url: Option<Url>,
    #[cfg_attr(not(feature = "feed"), allow(dead_code))]
    pub(crate) broker_feed_token: Option<Zeroizing<String>>,
    /// Gateway origin for the `/ws/v2` stream. A third origin with a third
    /// credential: a manager session is never sent to the gateway.
    #[cfg_attr(not(feature = "gateway-ws"), allow(dead_code))]
    pub(crate) gateway_base_url: Option<Url>,
    #[cfg_attr(not(feature = "gateway-ws"), allow(dead_code))]
    pub(crate) gateway_bearer_token: Option<Zeroizing<String>>,
    pub(crate) broker_id: Option<String>,
    pub(crate) manager_login: Option<String>,
    pub(crate) manager_password: Option<Zeroizing<String>>,
    pub(crate) server: Option<String>,
    pub(crate) session: RwLock<Option<StoredSession>>,
    pub(crate) reauth_lock: Mutex<()>,
    pub(crate) retry_policy: RetryPolicy,
    pub(crate) max_response_bytes: usize,
    pub(crate) login_expiry_hint: Duration,
    pub(crate) session_expires_in: RwLock<Option<Duration>>,
}

#[derive(Clone)]
pub struct Session {
    pub token: String,
    pub broker_id: Option<String>,
    pub raw: Value,
}

pub(crate) struct StoredSession {
    token: Zeroizing<String>,
    broker_id: Option<String>,
    raw: Value,
}

pub struct Rtx5ClientBuilder {
    base_url: Option<String>,
    market_data_base_url: Option<String>,
    broker_feed_token: Option<Zeroizing<String>>,
    gateway_base_url: Option<String>,
    gateway_bearer_token: Option<Zeroizing<String>>,
    broker_id: Option<String>,
    manager_login: Option<String>,
    manager_password: Option<Zeroizing<String>>,
    server: Option<String>,
    http: Option<HttpClient>,
    allow_insecure_http: bool,
    retry_policy: RetryPolicy,
    max_response_bytes: usize,
    login_expiry_hint: Duration,
}

impl Default for Rtx5ClientBuilder {
    fn default() -> Self {
        Self {
            base_url: None,
            market_data_base_url: None,
            broker_feed_token: None,
            gateway_base_url: None,
            gateway_bearer_token: None,
            broker_id: None,
            manager_login: None,
            manager_password: None,
            server: None,
            http: None,
            allow_insecure_http: false,
            retry_policy: RetryPolicy::default(),
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
            login_expiry_hint: DEFAULT_LOGIN_EXPIRY_HINT,
        }
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("token", &"<redacted>")
            .field("broker_id", &self.broker_id)
            .field("raw", &"<redacted>")
            .finish()
    }
}

impl Session {
    pub fn access_token(&self) -> &str {
        access_token_part(token_ref_from_value(&self.raw).unwrap_or(&self.token))
    }

    pub fn refresh_token(&self) -> Option<&str> {
        self.raw
            .get("refresh_token")
            .and_then(Value::as_str)
            .or_else(|| refresh_token_part(&self.token))
    }
}

impl Zeroize for Session {
    fn zeroize(&mut self) {
        self.token.zeroize();
        zeroize_value(&mut self.raw);
    }
}

impl Drop for StoredSession {
    fn drop(&mut self) {
        zeroize_value(&mut self.raw);
    }
}

impl StoredSession {
    fn public(&self) -> Session {
        Session {
            token: self.token.to_string(),
            broker_id: self.broker_id.clone(),
            raw: self.raw.clone(),
        }
    }
}

impl fmt::Debug for Rtx5Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rtx5Client")
            .field("base_url", &self.inner.base_url)
            .field("broker_id", &self.inner.broker_id)
            .field("retry_policy", &self.inner.retry_policy)
            .field("max_response_bytes", &self.inner.max_response_bytes)
            .finish()
    }
}

impl fmt::Debug for Rtx5ClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rtx5ClientBuilder")
            .field("base_url", &self.base_url)
            .field("market_data_base_url", &self.market_data_base_url)
            .field("broker_feed_token", &"<redacted>")
            .field("gateway_base_url", &self.gateway_base_url)
            .field("gateway_bearer_token", &"<redacted>")
            .field("broker_id", &self.broker_id)
            .field("manager_login", &self.manager_login)
            .field("manager_password", &"<redacted>")
            .field("server", &self.server)
            .field("allow_insecure_http", &self.allow_insecure_http)
            .field("retry_policy", &self.retry_policy)
            .field("max_response_bytes", &self.max_response_bytes)
            .field("login_expiry_hint", &self.login_expiry_hint)
            .finish()
    }
}

impl Rtx5Client {
    pub fn builder() -> Rtx5ClientBuilder {
        Rtx5ClientBuilder::default()
    }

    pub fn new(base_url: impl Into<String>) -> Result<Self> {
        Self::builder().base_url(base_url).build()
    }

    pub fn base_url(&self) -> &Url {
        &self.inner.base_url
    }

    /// Establish a manager session.
    ///
    /// Defaults to the canonical secure body-based login (`POST /Connect`) so the
    /// manager password is never placed in a URL/query string.
    pub async fn connect(&self) -> Result<Session> {
        self.auth().login_v2(self.manager_login_request()?).await
    }

    pub(crate) fn manager_login_request(&self) -> Result<ManagerLoginRequest> {
        let user = self
            .inner
            .manager_login
            .clone()
            .ok_or(Rtx5Error::MissingConfig("manager_login"))?;
        let password = self
            .inner
            .manager_password
            .as_ref()
            .map(|password| password.to_string())
            .ok_or(Rtx5Error::MissingConfig("manager_password"))?;
        let server = self
            .inner
            .server
            .clone()
            .ok_or(Rtx5Error::MissingConfig("server"))?;

        Ok(ManagerLoginRequest {
            user,
            password,
            server,
            broker_id: self.inner.broker_id.clone(),
        })
    }

    pub async fn disconnect(&self) -> Result<Value> {
        let token = self.bearer_token().await?;
        // Clear SDK-owned session material before any network result is returned.
        // Dropping StoredSession zeroizes its token and raw string values.
        self.clear_session().await;
        self.request(
            Method::GET,
            "/Disconnect",
            Vec::new(),
            None,
            Some(token),
            HeaderMap::new(),
        )
        .await
    }

    pub async fn session(&self) -> Option<Session> {
        self.inner
            .session
            .read()
            .await
            .as_ref()
            .map(StoredSession::public)
    }

    pub async fn session_token(&self) -> Result<String> {
        self.session()
            .await
            .map(|session| session.token)
            .ok_or(Rtx5Error::NotConnected)
    }

    /// Latest server TTL for the access token, or the configured login hint.
    /// This is advisory only; an HTTP 401 remains authoritative.
    pub async fn session_expires_in(&self) -> Option<Duration> {
        *self.inner.session_expires_in.read().await
    }

    pub(crate) async fn save_session(&self, session: Session) {
        *self.inner.session.write().await = Some(StoredSession {
            token: Zeroizing::new(session.token.clone()),
            broker_id: session.broker_id.clone(),
            raw: session.raw.clone(),
        });
        *self.inner.session_expires_in.write().await = Some(self.inner.login_expiry_hint);
    }

    async fn clear_session(&self) {
        self.inner.session.write().await.take();
        self.inner.session_expires_in.write().await.take();
    }

    pub(crate) async fn get_with_session(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
    ) -> Result<Value> {
        let token = self.bearer_token().await?;
        // Authenticate via `Authorization: Bearer` only. The legacy `?id=<token>`
        // query transport is deprecated server-side and leaks the session token
        // into URLs/proxy logs, so it is never appended here.
        self.request_safe_read(
            Method::GET,
            path,
            query,
            None,
            Some(token),
            HeaderMap::new(),
        )
        .await
    }

    /// Authenticated GET that is deliberately never retried or reauthenticated.
    /// Raw API calls and state-changing GET endpoints use this path.
    pub(crate) async fn get_with_session_no_replay(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
    ) -> Result<Value> {
        let token = self.bearer_token().await?;
        self.request(
            Method::GET,
            path,
            query,
            None,
            Some(token),
            HeaderMap::new(),
        )
        .await
    }

    pub(crate) async fn post_json_with_session(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
        body: Value,
    ) -> Result<Value> {
        let token = self.bearer_token().await?;
        self.request(
            Method::POST,
            path,
            query,
            Some(body),
            Some(token),
            HeaderMap::new(),
        )
        .await
    }

    /// Authenticated no-replay POST for a body containing secrets. The in-memory
    /// JSON strings are zeroized immediately after the request completes.
    pub(crate) async fn post_json_with_session_secret(
        &self,
        path: &str,
        body: Value,
    ) -> Result<Value> {
        let mut body = Some(body);
        let result = async {
            let token = self.bearer_token().await?;
            let url = self.url_for(path, &[])?;
            self.request_attempt(&Method::POST, &url, &body, Some(&token), &HeaderMap::new())
                .await
                .and_then(AttemptResponse::into_result)
        }
        .await;
        if let Some(body) = &mut body {
            zeroize_value(body);
        }
        result
    }

    pub(crate) async fn post_json_with_session_idempotent(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
        body: Value,
        idempotency_key: Option<String>,
    ) -> Result<IdempotentResponse> {
        // Validate/build the idempotency header before doing any I/O (see the GET
        // variant): a malformed key is rejected without a network round-trip.
        let headers = idempotency_headers(idempotency_key)?;
        let token = self.bearer_token().await?;
        self.request_replay_after_refresh(Method::POST, path, query, Some(body), token, headers)
            .await
    }

    /// Return the access half of the session token for `Authorization: Bearer`.
    ///
    /// Some backends cache the token as a `<access>|<refresh>` pipe string; only
    /// the access half is a valid bearer credential, so the refresh half (if any)
    /// is stripped here.
    pub(crate) async fn bearer_token(&self) -> Result<String> {
        let token = self.session_token().await?;
        Ok(access_token_part(&token).to_string())
    }

    pub(crate) async fn request(
        &self,
        method: Method,
        path: &str,
        query: Vec<(&str, String)>,
        body: Option<Value>,
        bearer_token: Option<String>,
        headers: HeaderMap,
    ) -> Result<Value> {
        let url = self.url_for(path, &query)?;
        let response = self
            .request_attempt(&method, &url, &body, bearer_token.as_deref(), &headers)
            .await?;
        response.into_result()
    }

    async fn request_safe_read(
        &self,
        method: Method,
        path: &str,
        query: Vec<(&str, String)>,
        body: Option<Value>,
        bearer_token: Option<String>,
        headers: HeaderMap,
    ) -> Result<Value> {
        let url = self.url_for(path, &query)?;
        let failed_token = bearer_token.clone();
        let first = self
            .request_with_retries(&method, &url, &body, bearer_token.as_deref(), &headers)
            .await;
        if !matches!(
            first,
            Err(Rtx5Error::Api {
                status: StatusCode::UNAUTHORIZED,
                ..
            })
        ) {
            return first;
        }

        let failed_token = failed_token.ok_or(Rtx5Error::NotConnected)?;
        self.refresh_if_stale(&failed_token).await?;
        let fresh_token = self.bearer_token().await?;
        self.request_attempt(&method, &url, &body, Some(&fresh_token), &headers)
            .await?
            .into_result()
    }

    async fn request_with_retries(
        &self,
        method: &Method,
        url: &Url,
        body: &Option<Value>,
        bearer_token: Option<&str>,
        headers: &HeaderMap,
    ) -> Result<Value> {
        let mut retry_number = 0;
        loop {
            match self
                .request_attempt(method, url, body, bearer_token, headers)
                .await
            {
                Ok(response)
                    if is_retryable_status(response.status)
                        && retry_number < self.inner.retry_policy.max_retries =>
                {
                    let delay = self.retry_delay(&response, retry_number);
                    tokio::time::sleep(delay.min(self.inner.retry_policy.max_delay)).await;
                    retry_number += 1;
                }
                Ok(response) => return response.into_result(),
                Err(Rtx5Error::Transport(ref source))
                    if (source.is_connect() || source.is_timeout())
                        && retry_number < self.inner.retry_policy.max_retries =>
                {
                    let delay = self.exponential_delay(retry_number);
                    tokio::time::sleep(delay).await;
                    retry_number += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn exponential_delay(&self, retry_number: u32) -> Duration {
        self.inner
            .retry_policy
            .base_delay
            .checked_mul(1_u32.checked_shl(retry_number).unwrap_or(u32::MAX))
            .unwrap_or(self.inner.retry_policy.max_delay)
            .min(self.inner.retry_policy.max_delay)
    }

    fn retry_delay(&self, response: &AttemptResponse, retry_number: u32) -> Duration {
        if response.status == StatusCode::TOO_MANY_REQUESTS
            && let Some(delay) = response.retry_after.clone().and_then(parse_retry_after)
        {
            return delay.min(self.inner.retry_policy.max_delay);
        }
        self.exponential_delay(retry_number)
    }

    async fn request_attempt(
        &self,
        method: &Method,
        url: &Url,
        body: &Option<Value>,
        bearer_token: Option<&str>,
        headers: &HeaderMap,
    ) -> Result<AttemptResponse> {
        let mut request = self
            .inner
            .http
            .request(method.clone(), url.clone())
            .headers(headers.clone());
        if let Some(token) = bearer_token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(body);
        }

        let mut response = request.send().await?;
        let status = response.status();
        let content_length = response.content_length();
        if content_length.is_some_and(|length| length > self.inner.max_response_bytes as u64) {
            return Err(Rtx5Error::ResponseTooLarge {
                limit: self.inner.max_response_bytes,
                content_length,
            });
        }
        let retry_after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .map(ToOwned::to_owned);
        let idempotency_status = response
            .headers()
            .get("x-idempotency-status")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| match value {
                "new" => Some(IdempotencyStatus::New),
                "replayed" => Some(IdempotencyStatus::Replayed),
                _ => None,
            });
        let mut bytes = Vec::with_capacity(
            content_length
                .unwrap_or(0)
                .min(self.inner.max_response_bytes as u64) as usize,
        );
        while let Some(chunk) = response.chunk().await? {
            if bytes.len().saturating_add(chunk.len()) > self.inner.max_response_bytes {
                return Err(Rtx5Error::ResponseTooLarge {
                    limit: self.inner.max_response_bytes,
                    content_length,
                });
            }
            bytes.extend_from_slice(&chunk);
        }
        let text = String::from_utf8(bytes).map_err(|_| Rtx5Error::ResponseDecode)?;
        Ok(AttemptResponse {
            status,
            text,
            retry_after,
            idempotency_status,
        })
    }

    async fn refresh_if_stale(&self, failed_token: &str) -> Result<()> {
        let _guard = self.inner.reauth_lock.lock().await;
        let current_token = self.bearer_token().await?;
        if current_token != failed_token {
            return Ok(());
        }
        let refresh_token = self
            .session()
            .await
            .and_then(|session| session.refresh_token().map(ToOwned::to_owned));
        let Some(refresh_token) = refresh_token.filter(|token| {
            !token.trim().is_empty()
                && token.len() <= MAX_OPAQUE_TOKEN_LEN
                && !token.chars().any(char::is_whitespace)
        }) else {
            self.clear_session().await;
            return Err(Rtx5Error::AuthenticationExpired);
        };
        let url = self.url_for("/api/v1/manager/auth/refresh", &[])?;
        let response = self
            .request_attempt(
                &Method::POST,
                &url,
                &Some(json!({ "refresh_token": refresh_token })),
                None,
                &HeaderMap::new(),
            )
            .await?;
        if response.status == StatusCode::UNAUTHORIZED {
            self.clear_session().await;
            return Err(Rtx5Error::AuthenticationExpired);
        }
        let raw = response.into_result()?;
        let pair = raw
            .get("access_token")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .zip(
                raw.get("refresh_token")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty()),
            );
        let Some((access, refresh)) = pair else {
            // A successful refresh consumes the presented refresh token. A
            // malformed success cannot safely retain the old credential pair.
            self.clear_session().await;
            return Err(Rtx5Error::MissingToken);
        };
        let (access, refresh) = (access.to_owned(), refresh.to_owned());
        let expires_in = raw
            .get("expires_in")
            .and_then(Value::as_u64)
            .map(Duration::from_secs);
        let mut session_guard = self.inner.session.write().await;
        let broker_id = session_guard
            .as_ref()
            .and_then(|session| session.broker_id.clone());
        let mut preserved_raw = session_guard
            .as_ref()
            .map(|session| session.raw.clone())
            .unwrap_or_else(|| Value::Object(Map::new()));
        if !preserved_raw.is_object() {
            preserved_raw = Value::Object(Map::new());
        }
        let object = preserved_raw.as_object_mut().expect("value is an object");
        object.insert("token".into(), Value::String(access.clone()));
        object.insert("access_token".into(), Value::String(access.clone()));
        object.insert("refresh_token".into(), Value::String(refresh.clone()));
        if let Some(value) = raw.get("expires_in") {
            object.insert("expires_in".into(), value.clone());
        }
        if let Some(value) = raw.get("token_type") {
            object.insert("token_type".into(), value.clone());
        }
        *session_guard = Some(StoredSession {
            token: Zeroizing::new(access.clone()),
            broker_id,
            raw: preserved_raw,
        });
        drop(session_guard);
        *self.inner.session_expires_in.write().await = expires_in;
        Ok(())
    }

    pub(crate) async fn refresh_current_session(&self) -> Result<Session> {
        let current = self.bearer_token().await?;
        self.refresh_if_stale(&current).await?;
        self.session().await.ok_or(Rtx5Error::AuthenticationExpired)
    }

    async fn request_replay_after_refresh(
        &self,
        method: Method,
        path: &str,
        query: Vec<(&str, String)>,
        body: Option<Value>,
        failed_token: String,
        headers: HeaderMap,
    ) -> Result<IdempotentResponse> {
        let url = self.url_for(path, &query)?;
        let first = self
            .request_attempt(&method, &url, &body, Some(&failed_token), &headers)
            .await?;
        if first.status != StatusCode::UNAUTHORIZED {
            return first.into_idempotent_result();
        }
        self.refresh_if_stale(&failed_token).await?;
        let fresh_token = self.bearer_token().await?;
        self.request_attempt(&method, &url, &body, Some(&fresh_token), &headers)
            .await?
            .into_idempotent_result()
    }

    pub(crate) fn url_for(&self, path: &str, query: &[(&str, String)]) -> Result<Url> {
        validate_request_path(path)?;
        let mut url = self.inner.base_url.clone();
        let normalized_path = path.trim_start_matches('/');
        let base_path = url.path().trim_end_matches('/');
        let joined = if normalized_path.is_empty() {
            if base_path.is_empty() {
                "/".to_string()
            } else {
                base_path.to_string()
            }
        } else if base_path.is_empty() || base_path == "/" {
            format!("/{normalized_path}")
        } else {
            format!("{base_path}/{normalized_path}")
        };
        url.set_path(&joined);
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    pub(crate) fn token_from_value(value: &Value) -> Option<String> {
        token_ref_from_value(value).map(ToOwned::to_owned)
    }

    pub(crate) fn broker_id_from_value(value: &Value) -> Option<String> {
        value
            .get("broker_id")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    }
}

impl Rtx5ClientBuilder {
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    /// Bridge/market-data origin used by the live feed. Required only for
    /// [`Rtx5Client::live_market_data`]; it never configures manager calls.
    pub fn market_data_base_url(mut self, market_data_base_url: impl Into<String>) -> Self {
        self.market_data_base_url = Some(market_data_base_url.into());
        self
    }

    /// Broker feed token for the live feed. It is sent only as the
    /// `X-Broker-Token` header, never in a URL.
    pub fn broker_feed_token(mut self, broker_feed_token: impl Into<String>) -> Self {
        self.broker_feed_token = Some(Zeroizing::new(broker_feed_token.into()));
        self
    }

    /// Gateway origin used by the `/ws/v2` stream. Required only for
    /// [`Rtx5Client::gateway_stream`]; it never configures manager calls.
    pub fn gateway_base_url(mut self, gateway_base_url: impl Into<String>) -> Self {
        self.gateway_base_url = Some(gateway_base_url.into());
        self
    }

    /// Gateway JWT for the `/ws/v2` stream. It is sent only as an
    /// `Authorization: Bearer` header, never in a URL.
    pub fn gateway_bearer_token(mut self, gateway_bearer_token: impl Into<String>) -> Self {
        self.gateway_bearer_token = Some(Zeroizing::new(gateway_bearer_token.into()));
        self
    }

    pub fn broker_id(mut self, broker_id: impl Into<String>) -> Self {
        self.broker_id = Some(broker_id.into());
        self
    }

    pub fn manager_login(mut self, manager_login: impl Into<String>) -> Self {
        self.manager_login = Some(manager_login.into());
        self
    }

    pub fn manager_password(mut self, manager_password: impl Into<String>) -> Self {
        self.manager_password = Some(Zeroizing::new(manager_password.into()));
        self
    }

    pub fn server(mut self, server: impl Into<String>) -> Self {
        self.server = Some(server.into());
        self
    }

    pub fn http_client(mut self, http: HttpClient) -> Self {
        self.http = Some(http);
        self
    }

    /// Opt in to a plaintext `http://` base URL.
    ///
    /// TLS is required by default (see `docs/SECURITY.md`). Plaintext is only acceptable
    /// for loopback/LAN/VPN testing; production traffic must use `https://`.
    pub fn allow_insecure_http(mut self, allow: bool) -> Self {
        self.allow_insecure_http = allow;
        self
    }

    /// Replace the safe-read retry policy. Set `max_retries` to zero to disable
    /// retries while retaining one initial attempt.
    pub fn retry_policy(mut self, policy: RetryPolicy) -> Self {
        self.retry_policy = policy;
        self
    }

    /// Set the maximum accepted response body size for every SDK request.
    pub fn max_response_bytes(mut self, max_response_bytes: usize) -> Self {
        self.max_response_bytes = max_response_bytes;
        self
    }

    /// Configure the advisory TTL used when login omits `expires_in`.
    /// This does not schedule proactive refresh; HTTP 401 stays authoritative.
    pub fn login_expiry_hint(mut self, hint: Duration) -> Self {
        self.login_expiry_hint = hint;
        self
    }

    pub fn build(self) -> Result<Rtx5Client> {
        if self.max_response_bytes == 0 {
            return Err(Rtx5Error::InvalidInput(
                "max_response_bytes must be greater than zero".into(),
            ));
        }
        if self.login_expiry_hint.is_zero() {
            return Err(Rtx5Error::InvalidInput(
                "login_expiry_hint must be greater than zero".into(),
            ));
        }
        if self.retry_policy.max_retries > 0 {
            if self.retry_policy.max_delay.is_zero() {
                return Err(Rtx5Error::InvalidInput(
                    "retry max_delay must be greater than zero when retries are enabled".into(),
                ));
            }
            if self.retry_policy.base_delay > self.retry_policy.max_delay {
                return Err(Rtx5Error::InvalidInput(
                    "retry base_delay must not exceed max_delay".into(),
                ));
            }
        }
        let base_url = self.base_url.ok_or(Rtx5Error::MissingConfig("base_url"))?;
        let mut base_url = Url::parse(&base_url)?;
        base_url.set_query(None);
        base_url.set_fragment(None);

        // Enforce TLS at the call boundary. Plaintext is rejected unless the
        // caller explicitly opted in, or the host is loopback (dev/test).
        let is_https = base_url.scheme() == "https";
        if !is_https && !self.allow_insecure_http && !is_loopback(&base_url) {
            return Err(Rtx5Error::InsecureBaseUrl(base_url.to_string()));
        }

        // The feed origin is a separate host and carries a separate credential,
        // so it is validated independently against the same TLS rule.
        let market_data_base_url = match self.market_data_base_url {
            Some(raw) => {
                let mut url = Url::parse(&raw)?;
                url.set_query(None);
                url.set_fragment(None);
                if url.scheme() != "https" && !self.allow_insecure_http && !is_loopback(&url) {
                    return Err(Rtx5Error::InsecureBaseUrl(url.to_string()));
                }
                Some(url)
            }
            None => None,
        };

        // The gateway is a third origin with a third credential. A manager
        // session is never sent to it, so it is validated on its own.
        let gateway_base_url = match self.gateway_base_url {
            Some(raw) => {
                let mut url = Url::parse(&raw)?;
                url.set_query(None);
                url.set_fragment(None);
                if url.scheme() != "https" && !self.allow_insecure_http && !is_loopback(&url) {
                    return Err(Rtx5Error::InsecureBaseUrl(url.to_string()));
                }
                Some(url)
            }
            None => None,
        };

        // Bind TLS to the whole request lifecycle, not just the base-URL string
        // (deployment-kit+sdk-NEW-05). When the base is https, build the default
        // client with `https_only(true)` so reqwest refuses any plaintext request
        // -- including a server-issued 30x redirect to an `http://` Location,
        // which the default redirect policy would otherwise follow in cleartext.
        // A caller-supplied client is respected as-is.
        let http = match self.http {
            Some(client) => client,
            None => build_default_http(is_https)?,
        };

        Ok(Rtx5Client {
            inner: Arc::new(Inner {
                http,
                base_url,
                market_data_base_url,
                broker_feed_token: self.broker_feed_token,
                gateway_base_url,
                gateway_bearer_token: self.gateway_bearer_token,
                broker_id: self.broker_id,
                manager_login: self.manager_login,
                manager_password: self.manager_password,
                server: self.server,
                session: RwLock::new(None),
                reauth_lock: Mutex::new(()),
                retry_policy: self.retry_policy,
                max_response_bytes: self.max_response_bytes,
                login_expiry_hint: self.login_expiry_hint,
                session_expires_in: RwLock::new(None),
            }),
        })
    }
}

struct AttemptResponse {
    status: StatusCode,
    text: String,
    retry_after: Option<String>,
    idempotency_status: Option<IdempotencyStatus>,
}

impl AttemptResponse {
    fn into_result(self) -> Result<Value> {
        if !self.status.is_success() {
            return Err(Rtx5Error::Api {
                status: self.status,
                body: self.text,
            });
        }
        parse_response_text(&self.text)
    }

    fn into_idempotent_result(self) -> Result<IdempotentResponse> {
        let idempotency_status = self.idempotency_status;
        Ok(IdempotentResponse {
            body: self.into_result()?,
            idempotency_status,
        })
    }
}

fn is_retryable_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS
            | StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    )
}

fn parse_retry_after(value: String) -> Option<Duration> {
    if let Ok(seconds) = value.trim().parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let deadline = httpdate::parse_http_date(value.trim()).ok()?;
    deadline.duration_since(SystemTime::now()).ok()
}

fn validate_request_path(path: &str) -> Result<()> {
    if path.contains(['\\', '?', '#'])
        || path.starts_with("//")
        || Url::parse(path).is_ok()
        || path.trim_start_matches('/').split('/').any(is_dot_segment)
    {
        return Err(Rtx5Error::InvalidInput(
            "request path must be relative and remain beneath the configured base URL".into(),
        ));
    }
    Ok(())
}

fn is_dot_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let mut decoded_dots = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'.' {
            decoded_dots += 1;
            index += 1;
        } else if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && hex_value(bytes[index + 1]) == Some(2)
            && hex_value(bytes[index + 2]) == Some(14)
        {
            decoded_dots += 1;
            index += 3;
        } else {
            return false;
        }
    }
    matches!(decoded_dots, 1 | 2)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn zeroize_value(value: &mut Value) {
    match value {
        Value::String(value) => value.zeroize(),
        Value::Array(values) => values.iter_mut().for_each(zeroize_value),
        Value::Object(values) => values.values_mut().for_each(zeroize_value),
        _ => {}
    }
}

/// Build the default reqwest client. When `https_only` is set, plaintext requests
/// (including redirect targets downgraded to `http://`) are rejected by reqwest,
/// closing the cleartext-redirect gap left by the URL-string TLS guard. Loopback
/// / opt-in plaintext bases pass `https_only = false` so they keep working.
///
/// The default client also carries finite request and connect timeouts so a hung
/// or black-holed backend fails fast instead of blocking the caller forever
/// (deploy-sdk-16). A caller who needs different limits supplies their own client
/// via [`Rtx5ClientBuilder::http_client`].
fn build_default_http(https_only: bool) -> Result<HttpClient> {
    HttpClient::builder()
        .https_only(https_only)
        .timeout(DEFAULT_REQUEST_TIMEOUT)
        .connect_timeout(DEFAULT_CONNECT_TIMEOUT)
        .build()
        .map_err(Rtx5Error::from)
}

/// Whether `url`'s host is a loopback address (where plaintext http is safe).
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Return the access-token half of a possibly `<access>|<refresh>` pipe token.
///
/// Only the *exact* `<access>|<refresh>` shape is unpacked: a single `|`
/// separating two non-empty halves. Any other token (no `|`, multiple `|`, or
/// an empty half) is returned verbatim, so an opaque backend session token that
/// legitimately contains `|` is never silently truncated into an invalid Bearer
/// credential (deployment-kit+sdk-NEW-04). JWTs (base64url) and `rtx5_rt_*`
/// (hex) never contain `|`, so the common cases are unaffected.
pub(crate) fn access_token_part(token: &str) -> &str {
    let mut parts = token.split('|');
    match (parts.next(), parts.next(), parts.next()) {
        // Exactly two non-empty halves => `<access>|<refresh>`: use access half.
        (Some(access), Some(refresh), None) if !access.is_empty() && !refresh.is_empty() => access,
        // Anything else (no pipe, >2 parts, or an empty half): leave untouched.
        _ => token,
    }
}

fn refresh_token_part(token: &str) -> Option<&str> {
    let mut parts = token.split('|');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(access), Some(refresh), None) if !access.is_empty() && !refresh.is_empty() => {
            Some(refresh)
        }
        _ => None,
    }
}

fn token_ref_from_value(value: &Value) -> Option<&str> {
    value
        .get("access_token")
        .or_else(|| value.get("token"))
        .or_else(|| value.get("session_token"))
        .or_else(|| value.get("id"))
        .and_then(Value::as_str)
}

/// Generate a cryptographically random idempotency key.
pub(crate) fn gen_idempotency_key() -> Result<String> {
    let mut random = [0_u8; 16];
    getrandom::fill(&mut random).map_err(|_| {
        Rtx5Error::InvalidInput("operating-system randomness is unavailable".into())
    })?;
    let mut key = String::from("rtx5-");
    for byte in random {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
    }
    Ok(key)
}

pub(crate) fn normalize_idempotency_key(idempotency_key: Option<String>) -> Result<String> {
    let key = match idempotency_key {
        Some(key) => key,
        None => gen_idempotency_key()?,
    };
    if !(8..=128).contains(&key.len()) || key.trim().len() != key.len() {
        return Err(Rtx5Error::InvalidInput(
            "idempotency key must be 8-128 non-whitespace characters".into(),
        ));
    }
    Ok(key)
}

/// Build the header map for a state-changing call, defaulting the idempotency key
/// when the caller did not supply one.
fn idempotency_headers(idempotency_key: Option<String>) -> Result<HeaderMap> {
    let key = normalize_idempotency_key(idempotency_key)?;
    let value = HeaderValue::from_str(&key)
        .map_err(|_| Rtx5Error::InvalidInput("idempotency key contains invalid bytes".into()))?;
    let mut headers = HeaderMap::new();
    // HeaderName::from_static requires lowercase; the wire header is canonicalized
    // to `Idempotency-Key` by the HTTP stack.
    headers.insert(HeaderName::from_static("idempotency-key"), value);
    Ok(headers)
}

/// Upper bound on a bare (non-JSON) 2xx body that we are willing to treat as an
/// opaque session token. Real tokens (JWTs, `rtx5_rt_*`, opaque session ids) are
/// well under this; anything larger is almost certainly an HTML error/maintenance
/// page or other document, not a credential (deploy-sdk-15).
const MAX_OPAQUE_TOKEN_LEN: usize = 4096;

/// Whether a non-JSON 2xx body looks like markup (HTML/XML) rather than a bare
/// token. Such a body must never be stored as a session token: a WAF / reverse
/// proxy / maintenance page can return `200 OK` with an HTML body, and wrapping it
/// as `{token: <html>}` would make `finish_login` accept the page as a credential
/// (deploy-sdk-15).
fn looks_like_markup(body: &str) -> bool {
    let head = body.trim_start();
    if !head.starts_with('<') {
        // A token is a single opaque blob; a real token never contains an angle
        // bracket. If markup appears anywhere, treat the body as a document.
        return body.contains('<') && body.contains('>');
    }
    true
}

pub(crate) fn parse_response_text(text: &str) -> Result<Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(json!({}));
    }

    match serde_json::from_str::<Value>(trimmed) {
        Ok(value) => Ok(value),
        Err(_) => {
            // A non-JSON 2xx body is only accepted as an opaque token when it is
            // plausibly a token: not markup and within a sane length bound. An HTML
            // WAF/maintenance page returned with a 200 must be rejected rather than
            // stored as the manager session token (deploy-sdk-15).
            if trimmed.len() > MAX_OPAQUE_TOKEN_LEN || looks_like_markup(trimmed) {
                return Err(Rtx5Error::InvalidInput(
                    "unexpected non-JSON response body (looks like an HTML/error page, \
                     not a token or JSON payload)"
                        .into(),
                ));
            }
            let mut map = Map::new();
            map.insert("token".to_string(), Value::String(trimmed.to_string()));
            map.insert("raw".to_string(), Value::String(trimmed.to_string()));
            Ok(Value::Object(map))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex as StdMutex;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::thread;

    fn http_response(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
        let mut response = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
        for (name, value) in headers {
            response.push_str(&format!("{name}: {value}\r\n"));
        }
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            && !headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("transfer-encoding"))
        {
            response.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        response.push_str("\r\n");
        let mut bytes = response.into_bytes();
        bytes.extend_from_slice(body);
        bytes
    }

    fn spawn_server<F>(requests: usize, handler: F) -> String
    where
        F: Fn(String) -> Vec<u8> + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        thread::spawn(move || {
            let mut workers = Vec::new();
            for stream in listener.incoming().take(requests) {
                let mut stream = stream.unwrap();
                let handler = Arc::clone(&handler);
                workers.push(thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut buffer = [0_u8; 4096];
                    let header_end = loop {
                        let read = stream.read(&mut buffer).unwrap();
                        if read == 0 {
                            return;
                        }
                        request.extend_from_slice(&buffer[..read]);
                        if let Some(position) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                            break position + 4;
                        }
                    };
                    let headers = String::from_utf8_lossy(&request[..header_end]);
                    let content_length = headers
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length: ")
                                .or_else(|| line.strip_prefix("Content-Length: "))
                        })
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    while request.len() < header_end + content_length {
                        let read = stream.read(&mut buffer).unwrap();
                        if read == 0 {
                            break;
                        }
                        request.extend_from_slice(&buffer[..read]);
                    }
                    let response = handler(String::from_utf8_lossy(&request).into_owned());
                    stream.write_all(&response).unwrap();
                }));
            }
            for worker in workers {
                worker.join().unwrap();
            }
        });
        format!("http://{address}")
    }

    async fn authenticated_client(base_url: &str, policy: RetryPolicy) -> Rtx5Client {
        let client = Rtx5Client::builder()
            .base_url(base_url)
            .manager_login("manager")
            .manager_password("password")
            .server("server")
            .retry_policy(policy)
            .build()
            .unwrap();
        client
            .save_session(Session {
                token: "old-token".into(),
                broker_id: None,
                raw: json!({"access_token": "old-token", "refresh_token": "old-refresh"}),
            })
            .await;
        client
    }

    #[test]
    fn builds_url_with_query_params() {
        let client = Rtx5Client::new("https://broker.example.com").unwrap();
        let url = client
            .url_for(
                "/AccountCreate",
                &[
                    ("id", "token".to_string()),
                    ("Group", "demo/STD".to_string()),
                ],
            )
            .unwrap();

        assert_eq!(
            url.as_str(),
            "https://broker.example.com/AccountCreate?id=token&Group=demo%2FSTD"
        );
    }

    #[test]
    fn preserves_base_path_prefix_and_rejects_escapes() {
        for (base, path, expected) in [
            ("https://host", "/Accounts", "https://host/Accounts"),
            ("https://host/", "/Accounts", "https://host/Accounts"),
            (
                "https://host/manager/api",
                "/Accounts",
                "https://host/manager/api/Accounts",
            ),
            (
                "https://host/manager/api/",
                "Accounts",
                "https://host/manager/api/Accounts",
            ),
            (
                "https://host/manager%20api",
                "Accounts",
                "https://host/manager%20api/Accounts",
            ),
        ] {
            let client = Rtx5Client::new(base).unwrap();
            assert_eq!(client.url_for(path, &[]).unwrap().as_str(), expected);
        }

        let client = Rtx5Client::new("https://host/prefix").unwrap();
        for invalid in [
            "https://evil.test/x",
            "//evil.test/x",
            "../x",
            "a/./b",
            "a/../b",
            "%2e%2e/admin",
            "%2E%2e/admin",
            "a/%2e/b",
            "a/.%2E/b",
            "a\\b",
            "a?x=1",
            "a#fragment",
        ] {
            assert!(matches!(
                client.url_for(invalid, &[]),
                Err(Rtx5Error::InvalidInput(_))
            ));
        }
    }

    #[test]
    fn validates_transport_policy_and_response_cap() {
        let invalid_policies = [
            RetryPolicy {
                max_retries: 1,
                base_delay: Duration::ZERO,
                max_delay: Duration::ZERO,
            },
            RetryPolicy {
                max_retries: 1,
                base_delay: Duration::from_secs(2),
                max_delay: Duration::from_secs(1),
            },
        ];
        for policy in invalid_policies {
            assert!(matches!(
                Rtx5Client::builder()
                    .base_url("https://host")
                    .retry_policy(policy)
                    .build(),
                Err(Rtx5Error::InvalidInput(_))
            ));
        }
        assert!(matches!(
            Rtx5Client::builder()
                .base_url("https://host")
                .max_response_bytes(0)
                .build(),
            Err(Rtx5Error::InvalidInput(_))
        ));
        assert!(
            Rtx5Client::builder()
                .base_url("https://host")
                .retry_policy(RetryPolicy {
                    max_retries: 0,
                    base_delay: Duration::from_secs(2),
                    max_delay: Duration::ZERO,
                })
                .build()
                .is_ok()
        );
    }

    #[tokio::test]
    async fn retries_safe_reads_but_not_mutations() {
        let safe_count = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&safe_count);
        let base = spawn_server(3, move |request| {
            if request.starts_with("GET /Accounts ") {
                let attempt = count.fetch_add(1, AtomicOrdering::SeqCst);
                if attempt < 2 {
                    return http_response("503 Service Unavailable", &[], b"busy");
                }
            }
            http_response("200 OK", &[], br#"{"ok":true}"#)
        });
        let client = authenticated_client(
            &base,
            RetryPolicy {
                max_retries: 2,
                base_delay: Duration::ZERO,
                max_delay: Duration::from_millis(1),
            },
        )
        .await;
        assert_eq!(client.accounts().list().await.unwrap()["ok"], true);
        assert_eq!(safe_count.load(AtomicOrdering::SeqCst), 3);

        let mutation_count = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&mutation_count);
        let base = spawn_server(1, move |_| {
            count.fetch_add(1, AtomicOrdering::SeqCst);
            http_response("503 Service Unavailable", &[], b"busy")
        });
        let client = authenticated_client(
            &base,
            RetryPolicy {
                max_retries: 2,
                base_delay: Duration::ZERO,
                max_delay: Duration::from_millis(1),
            },
        )
        .await;
        assert!(matches!(
            client
                .request(
                    Method::GET,
                    "/Mutation",
                    vec![],
                    None,
                    Some("old-token".into()),
                    idempotency_headers(Some("same-key".into())).unwrap(),
                )
                .await,
            Err(Rtx5Error::Api {
                status: StatusCode::SERVICE_UNAVAILABLE,
                ..
            })
        ));
        assert_eq!(mutation_count.load(AtomicOrdering::SeqCst), 1);
    }

    #[tokio::test]
    async fn group_delete_and_raw_get_never_replay() {
        for status in ["503 Service Unavailable", "401 Unauthorized"] {
            let group_count = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&group_count);
            let base = spawn_server(1, move |request| {
                assert!(request.starts_with("GET /GroupDelete?group=demo "));
                count.fetch_add(1, AtomicOrdering::SeqCst);
                http_response(status, &[], b"failed")
            });
            let client = authenticated_client(&base, RetryPolicy::default()).await;
            assert!(client.groups().delete("demo").await.is_err());
            assert_eq!(group_count.load(AtomicOrdering::SeqCst), 1);

            let raw_count = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&raw_count);
            let base = spawn_server(1, move |request| {
                assert!(request.starts_with("GET /custom-read "));
                count.fetch_add(1, AtomicOrdering::SeqCst);
                http_response(status, &[], b"failed")
            });
            let client = authenticated_client(&base, RetryPolicy::default()).await;
            assert!(client.raw().get("/custom-read", vec![]).await.is_err());
            assert_eq!(raw_count.load(AtomicOrdering::SeqCst), 1);
        }
    }

    #[tokio::test]
    async fn safe_read_reauthenticates_once_and_replay_stops_at_second_401() {
        let refresh_count = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&refresh_count);
        let base = spawn_server(3, move |request| {
            if request.starts_with("POST /api/v1/manager/auth/refresh ") {
                count.fetch_add(1, AtomicOrdering::SeqCst);
                assert!(request.contains(r#"{"refresh_token":"old-refresh"}"#));
                return http_response(
                    "200 OK",
                    &[],
                    br#"{"access_token":"new-token","refresh_token":"new-refresh","expires_in":3600,"token_type":"Bearer"}"#,
                );
            }
            if request.contains("authorization: Bearer new-token") {
                http_response("200 OK", &[], br#"{"ok":true}"#)
            } else {
                http_response("401 Unauthorized", &[], b"expired")
            }
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        assert_eq!(client.accounts().list().await.unwrap()["ok"], true);
        assert_eq!(refresh_count.load(AtomicOrdering::SeqCst), 1);

        let base = spawn_server(3, |request| {
            if request.starts_with("POST /api/v1/manager/auth/refresh ") {
                http_response(
                    "200 OK",
                    &[],
                    br#"{"access_token":"new-token","refresh_token":"new-refresh"}"#,
                )
            } else {
                http_response("401 Unauthorized", &[], b"still unauthorized")
            }
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        assert!(matches!(
            client.accounts().list().await,
            Err(Rtx5Error::Api {
                status: StatusCode::UNAUTHORIZED,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn post_reauthentication_replay_is_exactly_one_attempt() {
        let read_count = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&read_count);
        let base = spawn_server(3, move |request| {
            if request.starts_with("POST /api/v1/manager/auth/refresh ") {
                return http_response(
                    "200 OK",
                    &[],
                    br#"{"access_token":"new-token","refresh_token":"new-refresh"}"#,
                );
            }
            count.fetch_add(1, AtomicOrdering::SeqCst);
            if request.contains("authorization: Bearer new-token") {
                http_response("503 Service Unavailable", &[], b"busy")
            } else {
                http_response("401 Unauthorized", &[], b"expired")
            }
        });
        let client = authenticated_client(
            &base,
            RetryPolicy {
                max_retries: 3,
                base_delay: Duration::ZERO,
                max_delay: Duration::from_millis(1),
            },
        )
        .await;
        assert!(matches!(
            client.accounts().list().await,
            Err(Rtx5Error::Api {
                status: StatusCode::SERVICE_UNAVAILABLE,
                ..
            })
        ));
        assert_eq!(read_count.load(AtomicOrdering::SeqCst), 2);
    }

    #[tokio::test]
    async fn concurrent_401_reads_share_one_reauthentication() {
        let refresh_count = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&refresh_count);
        let base = spawn_server(5, move |request| {
            if request.starts_with("POST /api/v1/manager/auth/refresh ") {
                count.fetch_add(1, AtomicOrdering::SeqCst);
                http_response(
                    "200 OK",
                    &[],
                    br#"{"access_token":"new-token","refresh_token":"new-refresh"}"#,
                )
            } else if request.contains("authorization: Bearer new-token") {
                http_response("200 OK", &[], br#"{"ok":true}"#)
            } else {
                http_response("401 Unauthorized", &[], b"expired")
            }
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        let accounts_a = client.accounts();
        let accounts_b = client.accounts();
        let (a, b) = tokio::join!(accounts_a.list(), accounts_b.list());
        assert_eq!(a.unwrap()["ok"], true);
        assert_eq!(b.unwrap()["ok"], true);
        assert_eq!(refresh_count.load(AtomicOrdering::SeqCst), 1);
    }

    #[tokio::test]
    async fn finance_401_replay_reuses_identical_body_and_key_and_reports_status() {
        let finance_requests = Arc::new(StdMutex::new(Vec::<String>::new()));
        let captured = Arc::clone(&finance_requests);
        let base = spawn_server(3, move |request| {
            if request.starts_with("POST /api/v1/manager/auth/refresh ") {
                assert!(request.contains(r#"{"refresh_token":"old-refresh"}"#));
                return http_response(
                    "200 OK",
                    &[],
                    br#"{"access_token":"new-token","refresh_token":"new-refresh","expires_in":77}"#,
                );
            }
            captured.lock().unwrap().push(request.clone());
            if request.contains("authorization: Bearer new-token") {
                http_response(
                    "200 OK",
                    &[("X-Idempotency-Status", "replayed")],
                    br#"{"ok":true}"#,
                )
            } else {
                http_response("401 Unauthorized", &[], b"expired")
            }
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        let result = client
            .finance()
            .deposit_exact_with_idempotency_key(
                7,
                "12.50".parse().unwrap(),
                Some("same payload".into()),
                Some("stable-key-123".into()),
            )
            .await
            .unwrap();
        assert_eq!(result.idempotency_status, Some(IdempotencyStatus::Replayed));
        assert_eq!(result["ok"], true);
        assert_eq!(
            client.session_expires_in().await,
            Some(Duration::from_secs(77))
        );
        let requests = finance_requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let first_body = requests[0].split("\r\n\r\n").nth(1).unwrap();
        let replay_body = requests[1].split("\r\n\r\n").nth(1).unwrap();
        assert_eq!(first_body, replay_body);
        assert!(requests.iter().all(|request| {
            request.contains("idempotency-key: stable-key-123")
                && request.contains(r#""idempotency_key":"stable-key-123""#)
        }));
    }

    #[tokio::test]
    async fn concurrent_finance_401s_rotate_once_and_replay_each_once() {
        let refresh_count = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&refresh_count);
        let base = spawn_server(5, move |request| {
            if request.starts_with("POST /api/v1/manager/auth/refresh ") {
                count.fetch_add(1, AtomicOrdering::SeqCst);
                return http_response(
                    "200 OK",
                    &[],
                    br#"{"access_token":"new-token","refresh_token":"new-refresh"}"#,
                );
            }
            assert!(request.contains(r#""idempotency_key":"concurrent-key""#));
            if request.contains("authorization: Bearer new-token") {
                http_response(
                    "200 OK",
                    &[("X-Idempotency-Status", "replayed")],
                    br#"{"ok":true}"#,
                )
            } else {
                http_response("401 Unauthorized", &[], b"expired")
            }
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        let a = client.finance();
        let b = client.finance();
        let op_a = a.deposit_exact_with_idempotency_key(
            7,
            "1.25".parse().unwrap(),
            None,
            Some("concurrent-key".into()),
        );
        let op_b = b.deposit_exact_with_idempotency_key(
            7,
            "1.25".parse().unwrap(),
            None,
            Some("concurrent-key".into()),
        );
        let (a, b) = tokio::join!(op_a, op_b);
        assert_eq!(
            a.unwrap().idempotency_status,
            Some(IdempotencyStatus::Replayed)
        );
        assert_eq!(
            b.unwrap().idempotency_status,
            Some(IdempotencyStatus::Replayed)
        );
        assert_eq!(refresh_count.load(AtomicOrdering::SeqCst), 1);
    }

    #[tokio::test]
    async fn changed_finance_payload_with_same_key_surfaces_conflict() {
        let call = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&call);
        let base = spawn_server(2, move |request| {
            assert!(request.contains("idempotency-key: stable-key-123"));
            if seen.fetch_add(1, AtomicOrdering::SeqCst) == 0 {
                assert!(request.contains(r#""amount":1.25"#));
                http_response(
                    "200 OK",
                    &[("X-Idempotency-Status", "new")],
                    br#"{"ok":true}"#,
                )
            } else {
                assert!(request.contains(r#""amount":2.5"#));
                http_response("409 Conflict", &[], b"idempotency payload conflict")
            }
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        let first = client
            .finance()
            .deposit_exact_with_idempotency_key(
                7,
                "1.25".parse().unwrap(),
                None,
                Some("stable-key-123".into()),
            )
            .await
            .unwrap();
        assert_eq!(first.idempotency_status, Some(IdempotencyStatus::New));
        assert!(matches!(
            client
                .finance()
                .deposit_exact_with_idempotency_key(
                    7,
                    "2.5".parse().unwrap(),
                    None,
                    Some("stable-key-123".into()),
                )
                .await,
            Err(Rtx5Error::Api {
                status: StatusCode::CONFLICT,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn forbidden_never_triggers_refresh() {
        let base = spawn_server(1, |request| {
            assert!(request.starts_with("GET /Accounts "));
            http_response("403 Forbidden", &[], b"denied")
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        assert!(matches!(
            client.accounts().list().await,
            Err(Rtx5Error::Api {
                status: StatusCode::FORBIDDEN,
                ..
            })
        ));
        assert!(client.session().await.is_some());
    }

    #[tokio::test]
    async fn refresh_401_clears_rotating_pair_without_password_fallback() {
        let base = spawn_server(2, |request| {
            if request.starts_with("POST /api/v1/manager/auth/refresh ") {
                assert!(request.contains(r#"{"refresh_token":"old-refresh"}"#));
                http_response("401 Unauthorized", &[], b"expired refresh")
            } else {
                assert!(request.starts_with("GET /Accounts "));
                http_response("401 Unauthorized", &[], b"expired access")
            }
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        assert!(matches!(
            client.accounts().list().await,
            Err(Rtx5Error::AuthenticationExpired)
        ));
        assert!(client.session().await.is_none());
    }

    #[tokio::test]
    async fn refresh_preserves_login_identity_fields_and_tracks_server_ttl() {
        let base = spawn_server(1, |request| {
            assert!(request.starts_with("POST /api/v1/manager/auth/refresh "));
            http_response(
                "200 OK",
                &[],
                br#"{"access_token":"new-token","refresh_token":"new-refresh","expires_in":42,"token_type":"Bearer"}"#,
            )
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        client
            .save_session(Session {
                token: "old-token".into(),
                broker_id: Some("broker-a".into()),
                raw: json!({
                    "access_token":"old-token",
                    "refresh_token":"old-refresh",
                    "login":99,
                    "is_admin":true,
                    "broker_id":"broker-a",
                    "custom_identity":"keep-me"
                }),
            })
            .await;
        let session = client.auth().refresh().await.unwrap();
        assert_eq!(session.raw["login"], 99);
        assert_eq!(session.raw["is_admin"], true);
        assert_eq!(session.raw["broker_id"], "broker-a");
        assert_eq!(session.raw["custom_identity"], "keep-me");
        assert_eq!(session.access_token(), "new-token");
        assert_eq!(session.refresh_token(), Some("new-refresh"));
        assert_eq!(
            client.session_expires_in().await,
            Some(Duration::from_secs(42))
        );
    }

    #[tokio::test]
    async fn unusable_refresh_material_clears_stale_session_without_io() {
        for (token, raw) in [
            ("access", json!({"access_token":"access"})),
            (
                "access",
                json!({"access_token":"access","refresh_token":""}),
            ),
            (
                "access|bad refresh",
                json!({"access_token":"access|bad refresh"}),
            ),
        ] {
            let client = Rtx5Client::new("http://127.0.0.1:9").unwrap();
            client
                .save_session(Session {
                    token: token.into(),
                    broker_id: None,
                    raw,
                })
                .await;
            assert!(matches!(
                client.auth().refresh().await,
                Err(Rtx5Error::AuthenticationExpired)
            ));
            assert!(client.session().await.is_none());
            assert_eq!(client.session_expires_in().await, None);
        }
    }

    #[tokio::test]
    async fn login_expiry_hint_is_configurable_and_advisory() {
        let client = Rtx5Client::builder()
            .base_url("http://127.0.0.1:9")
            .login_expiry_hint(Duration::from_secs(123))
            .build()
            .unwrap();
        client
            .save_session(Session {
                token: "access".into(),
                broker_id: None,
                raw: json!({"access_token":"access","refresh_token":"refresh"}),
            })
            .await;
        assert_eq!(
            client.session_expires_in().await,
            Some(Duration::from_secs(123))
        );
        assert!(
            Rtx5Client::builder()
                .base_url("https://host")
                .login_expiry_hint(Duration::ZERO)
                .build()
                .is_err()
        );
    }

    #[tokio::test]
    async fn connect_posts_canonical_body_without_query_or_broker_id() {
        let base = spawn_server(1, |request| {
            assert!(request.starts_with("POST /Connect HTTP/1.1"));
            assert!(!request.starts_with("POST /Connect?"));
            assert!(request.contains(r#""user":"manager""#));
            assert!(request.contains(r#""password":"secret""#));
            assert!(request.contains(r#""server":"srv""#));
            assert!(!request.contains("broker_id"));
            http_response(
                "200 OK",
                &[],
                br#"{"token":"access","refresh_token":"refresh","login":1,"is_admin":true,"broker_id":"b"}"#,
            )
        });
        let client = Rtx5Client::builder()
            .base_url(base)
            .manager_login("manager")
            .manager_password("secret")
            .server("srv")
            .broker_id("not-on-wire")
            .build()
            .unwrap();
        let session = client.connect().await.unwrap();
        assert_eq!(session.access_token(), "access");
        assert_eq!(session.refresh_token(), Some("refresh"));
    }

    #[tokio::test]
    async fn response_body_cap_covers_declared_chunked_exact_and_errors() {
        let declared = spawn_server(1, |_| {
            http_response("200 OK", &[("Content-Length", "100")], b"short")
        });
        let client = Rtx5Client::builder()
            .base_url(declared)
            .max_response_bytes(5)
            .build()
            .unwrap();
        assert!(matches!(
            client
                .request(Method::GET, "/x", vec![], None, None, HeaderMap::new())
                .await,
            Err(Rtx5Error::ResponseTooLarge {
                content_length: Some(100),
                ..
            })
        ));

        let chunked = spawn_server(1, |_| {
            http_response(
                "200 OK",
                &[("Transfer-Encoding", "chunked")],
                b"3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n",
            )
        });
        let client = Rtx5Client::builder()
            .base_url(chunked)
            .max_response_bytes(5)
            .build()
            .unwrap();
        assert!(matches!(
            client
                .request(Method::GET, "/x", vec![], None, None, HeaderMap::new())
                .await,
            Err(Rtx5Error::ResponseTooLarge {
                content_length: None,
                ..
            })
        ));

        let exact = spawn_server(1, |_| http_response("200 OK", &[], b"abcde"));
        let client = Rtx5Client::builder()
            .base_url(exact)
            .max_response_bytes(5)
            .build()
            .unwrap();
        assert_eq!(
            client
                .request(Method::GET, "/x", vec![], None, None, HeaderMap::new())
                .await
                .unwrap()["token"],
            "abcde"
        );

        let error = spawn_server(1, |_| {
            http_response("500 Internal Server Error", &[], b"secret")
        });
        let client = Rtx5Client::builder()
            .base_url(error)
            .max_response_bytes(5)
            .build()
            .unwrap();
        assert!(matches!(
            client
                .request(Method::GET, "/x", vec![], None, None, HeaderMap::new())
                .await,
            Err(Rtx5Error::ResponseTooLarge { .. })
        ));

        let invalid_utf8 = spawn_server(1, |_| http_response("200 OK", &[], &[0xff, 0xfe]));
        let client = Rtx5Client::builder()
            .base_url(invalid_utf8)
            .build()
            .unwrap();
        assert!(matches!(
            client
                .request(Method::GET, "/x", vec![], None, None, HeaderMap::new())
                .await,
            Err(Rtx5Error::ResponseDecode)
        ));
    }

    #[tokio::test]
    async fn disconnect_clears_session_even_when_request_fails() {
        let base = spawn_server(1, |_| {
            http_response("500 Internal Server Error", &[], b"failed")
        });
        let client = authenticated_client(&base, RetryPolicy::default()).await;
        assert!(client.disconnect().await.is_err());
        assert!(client.session().await.is_none());
    }

    #[test]
    fn session_accessors_debug_and_explicit_zeroize_are_secret_safe() {
        let mut session = Session {
            token: "access-secret|refresh-secret".into(),
            broker_id: Some("broker".into()),
            raw: json!({"refresh_token":"json-refresh", "nested":["raw-secret"]}),
        };
        assert_eq!(session.access_token(), "access-secret");
        assert_eq!(session.refresh_token(), Some("json-refresh"));
        let shown = format!("{session:?}");
        for secret in [
            "access-secret",
            "refresh-secret",
            "json-refresh",
            "raw-secret",
        ] {
            assert!(!shown.contains(secret));
        }
        session.zeroize();
        assert!(session.token.is_empty());
        assert_eq!(session.raw["refresh_token"], "");
        assert_eq!(session.raw["nested"][0], "");

        let pipe = Session {
            token: "a|b".into(),
            broker_id: None,
            raw: json!({}),
        };
        assert_eq!(pipe.refresh_token(), Some("b"));
        let malformed = Session {
            token: "a|b|c".into(),
            broker_id: None,
            raw: json!({}),
        };
        assert_eq!(malformed.access_token(), "a|b|c");
        assert_eq!(malformed.refresh_token(), None);

        let json_precedence = Session {
            token: "fallback".into(),
            broker_id: None,
            raw: json!({
                "access_token": "first",
                "token": "second",
                "session_token": "third",
                "id": "fourth"
            }),
        };
        assert_eq!(json_precedence.access_token(), "first");
    }

    #[test]
    fn retry_after_supports_delta_date_and_past_fallback() {
        assert_eq!(parse_retry_after("2".into()), Some(Duration::from_secs(2)));
        let future = SystemTime::now() + Duration::from_secs(5);
        assert!(parse_retry_after(httpdate::fmt_http_date(future)).is_some());
        assert!(parse_retry_after("Thu, 01 Jan 1970 00:00:00 GMT".into()).is_none());
        assert!(parse_retry_after("invalid".into()).is_none());
    }

    #[test]
    fn retry_after_only_controls_429_delay() {
        let client = Rtx5Client::builder()
            .base_url("https://host")
            .retry_policy(RetryPolicy {
                max_retries: 1,
                base_delay: Duration::from_millis(7),
                max_delay: Duration::from_secs(30),
            })
            .build()
            .unwrap();
        let response = |status| AttemptResponse {
            status,
            text: String::new(),
            retry_after: Some("20".into()),
            idempotency_status: None,
        };
        assert_eq!(
            client.retry_delay(&response(StatusCode::TOO_MANY_REQUESTS), 0),
            Duration::from_secs(20)
        );
        assert_eq!(
            client.retry_delay(&response(StatusCode::SERVICE_UNAVAILABLE), 0),
            Duration::from_millis(7)
        );
    }

    #[test]
    fn builder_owned_password_is_zeroizing_on_replacement_and_drop() {
        let builder = Rtx5Client::builder().manager_password("first-secret");
        let password: &Zeroizing<String> = builder.manager_password.as_ref().unwrap();
        assert_eq!(password.as_str(), "first-secret");

        // Assigning the second Zeroizing value drops (and therefore zeroizes) the
        // first; dropping the builder applies the same guarantee to the second.
        let builder = builder.manager_password("second-secret");
        let password: &Zeroizing<String> = builder.manager_password.as_ref().unwrap();
        assert_eq!(password.as_str(), "second-secret");
        drop(builder);
    }

    #[test]
    fn parses_plain_connect_token() {
        let value = parse_response_text("manager-session-token").unwrap();
        assert_eq!(
            Rtx5Client::token_from_value(&value).unwrap(),
            "manager-session-token"
        );
    }

    // deploy-sdk-15: a 2xx HTML body (WAF / maintenance / proxy page) must NOT be
    // stored as a session token -- it is rejected as an invalid response.
    #[test]
    fn rejects_html_body_as_token() {
        let html = "<!DOCTYPE html><html><body><h1>503 maintenance</h1></body></html>";
        let err = parse_response_text(html).unwrap_err();
        assert!(matches!(err, Rtx5Error::InvalidInput(_)), "got {err:?}");

        // Markup that does not start with '<' but clearly contains a tag is also
        // rejected (e.g. a body with a leading BOM/whitespace artifact + markup).
        let err2 = parse_response_text("error: <html>blocked</html>").unwrap_err();
        assert!(matches!(err2, Rtx5Error::InvalidInput(_)), "got {err2:?}");
    }

    // deploy-sdk-15: an oversized non-JSON body is rejected rather than wrapped as
    // a token (a real token is small; a large blob is a document/page).
    #[test]
    fn rejects_oversized_non_json_body_as_token() {
        let big = "a".repeat(MAX_OPAQUE_TOKEN_LEN + 1);
        let err = parse_response_text(&big).unwrap_err();
        assert!(matches!(err, Rtx5Error::InvalidInput(_)), "got {err:?}");
    }

    // deploy-sdk-15: a small, non-markup opaque token is still accepted (the
    // legitimate bare-token backend contract is preserved). Valid JSON is unchanged.
    #[test]
    fn accepts_plausible_opaque_token_and_json() {
        // Bare opaque token still wraps into {token,raw}.
        let v = parse_response_text("rtx5_rt_deadbeefcafef00d").unwrap();
        assert_eq!(
            Rtx5Client::token_from_value(&v).unwrap(),
            "rtx5_rt_deadbeefcafef00d"
        );
        // A JWT (contains '.', no angle brackets) is accepted.
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig";
        let vj = parse_response_text(jwt).unwrap();
        assert_eq!(Rtx5Client::token_from_value(&vj).unwrap(), jwt);
        // Valid JSON passes through unchanged.
        let j = parse_response_text(r#"{"access_token":"abc"}"#).unwrap();
        assert_eq!(Rtx5Client::token_from_value(&j).unwrap(), "abc");
        // Empty body -> empty object.
        assert_eq!(parse_response_text("   ").unwrap(), json!({}));
    }

    // deploy-sdk-16: the default client builds with finite timeouts set (a hung
    // backend must not block forever). We assert construction succeeds with the
    // timeouts applied for both the https_only and plaintext paths.
    #[test]
    fn default_client_has_finite_timeouts() {
        // Both branches must build successfully with .timeout()/.connect_timeout().
        assert!(build_default_http(true).is_ok());
        assert!(build_default_http(false).is_ok());
        // Sanity: the configured constants are non-zero, finite durations.
        assert!(DEFAULT_REQUEST_TIMEOUT > Duration::ZERO);
        assert!(DEFAULT_CONNECT_TIMEOUT > Duration::ZERO);
        assert!(DEFAULT_CONNECT_TIMEOUT <= DEFAULT_REQUEST_TIMEOUT);
    }

    // deploy-sdk-12: plaintext http base URL is rejected by default.
    #[test]
    fn rejects_plaintext_http_for_public_host() {
        let err = Rtx5Client::new("http://broker.example.com").unwrap_err();
        assert!(matches!(err, Rtx5Error::InsecureBaseUrl(_)), "got {err:?}");
    }

    // deploy-sdk-12: explicit opt-in allows plaintext (LAN/VPN testing).
    #[test]
    fn allows_plaintext_http_when_opted_in() {
        let client = Rtx5Client::builder()
            .base_url("http://broker.example.com")
            .allow_insecure_http(true)
            .build()
            .unwrap();
        assert_eq!(client.base_url().scheme(), "http");
    }

    // deploy-sdk-12: loopback plaintext is allowed without opt-in (dev/test).
    #[test]
    fn allows_plaintext_http_for_loopback() {
        assert!(Rtx5Client::new("http://127.0.0.1:8090").is_ok());
        assert!(Rtx5Client::new("http://localhost:8090").is_ok());
        assert!(Rtx5Client::new("http://[::1]:8090").is_ok());
    }

    #[test]
    fn https_base_url_is_accepted() {
        assert!(Rtx5Client::new("https://broker.example.com").is_ok());
    }

    // deploy-sdk-11: only the access half of a pipe token is used for Bearer auth.
    #[test]
    fn strips_refresh_half_of_pipe_token() {
        assert_eq!(access_token_part("access123|refresh456"), "access123");
        assert_eq!(access_token_part("access-only"), "access-only");
    }

    // deployment-kit+sdk-NEW-04: only the exact `<access>|<refresh>` shape is
    // unpacked; any other token (no pipe, >2 parts, or an empty half) is returned
    // verbatim so an opaque session token is never silently truncated.
    #[test]
    fn pipe_split_only_unpacks_exact_two_nonempty_halves() {
        // Exact two-half shape: access half returned.
        assert_eq!(access_token_part("a|b"), "a");
        // No pipe: opaque token returned whole.
        assert_eq!(access_token_part("opaque-token"), "opaque-token");
        // More than two parts: not the documented shape, returned verbatim.
        assert_eq!(access_token_part("a|b|c"), "a|b|c");
        // Empty access half: returned verbatim (truncating would yield "").
        assert_eq!(access_token_part("|refresh"), "|refresh");
        // Empty refresh half: returned verbatim.
        assert_eq!(access_token_part("access|"), "access|");
        // A realistic JWT (no pipe) is untouched.
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig";
        assert_eq!(access_token_part(jwt), jwt);
    }

    // deployment-kit+sdk-NEW-05: the default client for an https base is built
    // with https_only so plaintext (incl. downgraded redirect targets) is refused.
    #[test]
    fn default_https_client_builds_with_https_only() {
        // https base => https_only client; must construct successfully.
        assert!(build_default_http(true).is_ok());
        // loopback / opt-in plaintext base => non-https_only client still builds.
        assert!(build_default_http(false).is_ok());
        // End-to-end: an https client builds via the public builder.
        assert!(Rtx5Client::new("https://broker.example.com").is_ok());
        // Loopback plaintext still works (https_only=false path).
        assert!(Rtx5Client::new("http://127.0.0.1:8090").is_ok());
    }

    // deploy-sdk-13: generated idempotency keys are unique per logical mutation.
    #[test]
    fn idempotency_keys_are_unique() {
        let a = gen_idempotency_key();
        let b = gen_idempotency_key();
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_ne!(a, b);
        assert!(a.starts_with("rtx5-"));
    }

    // deploy-sdk-13: a caller-supplied key is preserved; empty is rejected.
    #[test]
    fn idempotency_headers_use_supplied_key() {
        let headers = idempotency_headers(Some("my-key-123".into())).unwrap();
        assert_eq!(headers.get("idempotency-key").unwrap(), "my-key-123");
        assert!(idempotency_headers(Some("   ".into())).is_err());
        // None -> auto-generated, still present.
        assert!(
            idempotency_headers(None)
                .unwrap()
                .contains_key("idempotency-key")
        );
    }
}
