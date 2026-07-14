use crate::error::{Result, Rtx5Error};
use crate::types::ManagerLoginRequest;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client as HttpClient, Method};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;
use url::{Host, Url};

/// Monotonic counter mixed into generated idempotency keys so two keys minted in
/// the same nanosecond still differ.
static IDEMPOTENCY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Default overall request timeout for the built-in client. A hung backend must
/// not block the caller indefinitely (deploy-sdk-16).
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Default TCP/TLS connect timeout for the built-in client (deploy-sdk-16).
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct Rtx5Client {
    pub(crate) inner: Arc<Inner>,
}

#[derive(Debug)]
pub(crate) struct Inner {
    pub(crate) http: HttpClient,
    pub(crate) base_url: Url,
    pub(crate) broker_id: Option<String>,
    pub(crate) manager_login: Option<String>,
    pub(crate) manager_password: Option<String>,
    pub(crate) server: Option<String>,
    pub(crate) session: RwLock<Option<Session>>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub token: String,
    pub broker_id: Option<String>,
    pub raw: Value,
}

#[derive(Debug, Default)]
pub struct Rtx5ClientBuilder {
    base_url: Option<String>,
    broker_id: Option<String>,
    manager_login: Option<String>,
    manager_password: Option<String>,
    server: Option<String>,
    http: Option<HttpClient>,
    allow_insecure_http: bool,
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
    /// Defaults to the secure body-based login (`POST /api/v2/auth/login`) so the
    /// manager password is never placed in a URL/query string. The legacy
    /// `GET /Connect` transport is still reachable via
    /// [`AuthApi::connect_manager_legacy`] for backends that have not migrated.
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
            .clone()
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
        let response = self.get_with_session("/Disconnect", Vec::new()).await?;
        *self.inner.session.write().await = None;
        Ok(response)
    }

    pub async fn session(&self) -> Option<Session> {
        self.inner.session.read().await.clone()
    }

    pub async fn session_token(&self) -> Result<String> {
        self.session()
            .await
            .map(|session| session.token)
            .ok_or(Rtx5Error::NotConnected)
    }

    pub(crate) async fn save_session(&self, session: Session) {
        *self.inner.session.write().await = Some(session);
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

    /// Idempotent state-changing GET: same as [`get_with_session`] but attaches an
    /// `Idempotency-Key` header so a retried mutation is de-duplicated server-side.
    pub(crate) async fn get_with_session_idempotent(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        // Validate/build the idempotency header before doing any I/O so a
        // malformed caller-supplied key (e.g. empty/whitespace) is rejected without
        // a network round-trip.
        let headers = idempotency_headers(idempotency_key)?;
        let token = self.bearer_token().await?;
        self.request(Method::GET, path, query, None, Some(token), headers)
            .await
    }

    pub(crate) async fn post_json_with_session(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
        body: Value,
    ) -> Result<Value> {
        self.post_json_with_session_idempotent(path, query, body, None)
            .await
    }

    pub(crate) async fn post_json_with_session_idempotent(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
        body: Value,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        // Validate/build the idempotency header before doing any I/O (see the GET
        // variant): a malformed key is rejected without a network round-trip.
        let headers = idempotency_headers(idempotency_key)?;
        let token = self.bearer_token().await?;
        self.request(Method::POST, path, query, Some(body), Some(token), headers)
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
        let mut request = self.inner.http.request(method, url).headers(headers);
        if let Some(token) = bearer_token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }

        let response = request.send().await?;
        let status = response.status();
        let text = response.text().await?;

        if !status.is_success() {
            return Err(Rtx5Error::Api { status, body: text });
        }

        parse_response_text(&text)
    }

    pub(crate) fn url_for(&self, path: &str, query: &[(&str, String)]) -> Result<Url> {
        let mut url = self.inner.base_url.clone();
        let normalized_path = path.trim_start_matches('/');
        url.set_path(normalized_path);
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    pub(crate) fn token_from_value(value: &Value) -> Option<String> {
        value
            .get("access_token")
            .or_else(|| value.get("token"))
            .or_else(|| value.get("session_token"))
            .or_else(|| value.get("id"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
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

    pub fn broker_id(mut self, broker_id: impl Into<String>) -> Self {
        self.broker_id = Some(broker_id.into());
        self
    }

    pub fn manager_login(mut self, manager_login: impl Into<String>) -> Self {
        self.manager_login = Some(manager_login.into());
        self
    }

    pub fn manager_password(mut self, manager_password: impl Into<String>) -> Self {
        self.manager_password = Some(manager_password.into());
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
    /// TLS is required by default ([`SECURITY.md`]). Plaintext is only acceptable
    /// for loopback/LAN/VPN testing; production traffic must use `https://`.
    pub fn allow_insecure_http(mut self, allow: bool) -> Self {
        self.allow_insecure_http = allow;
        self
    }

    pub fn build(self) -> Result<Rtx5Client> {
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
                broker_id: self.broker_id,
                manager_login: self.manager_login,
                manager_password: self.manager_password,
                server: self.server,
                session: RwLock::new(None),
            }),
        })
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

/// Generate a unique, dependency-free idempotency key (time + monotonic counter).
pub(crate) fn gen_idempotency_key() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = IDEMPOTENCY_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("rtx5-{nanos:032x}-{seq:016x}")
}

/// Build the header map for a state-changing call, defaulting the idempotency key
/// when the caller did not supply one.
fn idempotency_headers(idempotency_key: Option<String>) -> Result<HeaderMap> {
    let key = idempotency_key.unwrap_or_else(gen_idempotency_key);
    if key.trim().is_empty() {
        return Err(Rtx5Error::InvalidInput(
            "idempotency key must not be empty".into(),
        ));
    }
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
        assert_ne!(a, b);
        assert!(a.starts_with("rtx5-"));
    }

    // deploy-sdk-13: a caller-supplied key is preserved; empty is rejected.
    #[test]
    fn idempotency_headers_use_supplied_key() {
        let headers = idempotency_headers(Some("my-key".into())).unwrap();
        assert_eq!(headers.get("idempotency-key").unwrap(), "my-key");
        assert!(idempotency_headers(Some("   ".into())).is_err());
        // None -> auto-generated, still present.
        assert!(
            idempotency_headers(None)
                .unwrap()
                .contains_key("idempotency-key")
        );
    }
}
