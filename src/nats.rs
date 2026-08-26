//! Backend-only, account-scoped Core NATS position notifications.
//!
//! This module intentionally does not expose JetStream, arbitrary subjects, or
//! the underlying NATS client. Core subscriptions are ephemeral: callers must
//! reconcile from [`crate::TradingApi::positions`] at bootstrap and whenever a
//! reconciliation item is emitted.

use crate::{Result, Rtx5Error};
use futures_util::StreamExt;
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::fmt;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::broadcast;
use zeroize::Zeroizing;

const DEFAULT_CLIENT_NAME: &str = "rtx5-sdk";
const STATUS_CAPACITY: usize = 64;

/// An owned NATS secret that is zeroized on drop and always redacted in debug output.
pub struct NatsSecret(Zeroizing<String>);

impl NatsSecret {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        if value.is_empty() {
            return Err(Rtx5Error::InvalidInput(
                "nats password must not be empty".to_string(),
            ));
        }
        Ok(Self(Zeroizing::new(value)))
    }

    fn expose(&self) -> String {
        self.0.to_string()
    }
}

impl fmt::Debug for NatsSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NatsSecret(<redacted>)")
    }
}

/// Server-side NATS authentication. This is separate from RTX5 manager auth.
pub enum NatsAuth {
    /// Standard NATS JWT/NKey credentials file.
    CredentialsFile(PathBuf),
    UserPassword {
        username: String,
        password: NatsSecret,
    },
}

impl fmt::Debug for NatsAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CredentialsFile(_) => f.write_str("CredentialsFile(<redacted>)"),
            Self::UserPassword { .. } => f.write_str("UserPassword(<redacted>)"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NatsConnectionState {
    Connected,
    Disconnected,
    Reconnected,
    LameDuckMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileReason {
    Bootstrap,
    Reconnected,
    ConnectionError,
    InvalidPayload,
    StatusEventsLagged,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PositionEvent {
    pub login: i64,
    pub subject: String,
    pub event_type: Option<String>,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PositionStreamItem {
    Connection(NatsConnectionState),
    Event(PositionEvent),
    ReconcileRequired(ReconcileReason),
    InvalidPayload { subject: String, reason: String },
    TransportError { message: String },
}

#[derive(Debug, Clone)]
enum InternalStatus {
    Connection(NatsConnectionState),
    Error(&'static str),
}

pub struct NatsPositionClientBuilder {
    server: Option<String>,
    auth: Option<NatsAuth>,
    client_name: String,
    allow_insecure_loopback: bool,
}

impl fmt::Debug for NatsPositionClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let server = self.server.as_ref().map(|_| "<configured>");
        f.debug_struct("NatsPositionClientBuilder")
            .field("server", &server)
            .field("auth", &self.auth)
            .field("client_name", &self.client_name)
            .field("allow_insecure_loopback", &self.allow_insecure_loopback)
            .finish()
    }
}

impl Default for NatsPositionClientBuilder {
    fn default() -> Self {
        Self {
            server: None,
            auth: None,
            client_name: DEFAULT_CLIENT_NAME.to_string(),
            allow_insecure_loopback: false,
        }
    }
}

impl NatsPositionClientBuilder {
    pub fn server(mut self, server: impl Into<String>) -> Self {
        self.server = Some(server.into());
        self
    }

    pub fn auth(mut self, auth: NatsAuth) -> Self {
        self.auth = Some(auth);
        self
    }

    pub fn client_name(mut self, name: impl Into<String>) -> Self {
        self.client_name = name.into();
        self
    }

    pub fn allow_insecure_loopback(mut self, allow: bool) -> Self {
        self.allow_insecure_loopback = allow;
        self
    }

    pub async fn connect(self) -> Result<NatsPositionClient> {
        let server = self.server.ok_or(Rtx5Error::MissingConfig("nats_server"))?;
        let auth = self.auth.ok_or(Rtx5Error::MissingConfig("nats_auth"))?;
        validate_client_name(&self.client_name)?;
        validate_auth(&auth)?;
        validate_server(&server, self.allow_insecure_loopback)?;

        let (status_tx, _) = broadcast::channel(STATUS_CAPACITY);
        let callback_tx = status_tx.clone();
        let disconnected = Arc::new(AtomicBool::new(false));
        let callback_disconnected = disconnected.clone();
        let mut options = async_nats::ConnectOptions::new()
            .name(self.client_name)
            .event_callback(move |event| {
                let tx = callback_tx.clone();
                let disconnected = callback_disconnected.clone();
                async move {
                    let status = match event {
                        async_nats::Event::Disconnected => {
                            disconnected.store(true, Ordering::Release);
                            Some(InternalStatus::Connection(
                                NatsConnectionState::Disconnected,
                            ))
                        }
                        async_nats::Event::Connected
                            if disconnected.swap(false, Ordering::AcqRel) =>
                        {
                            Some(InternalStatus::Connection(NatsConnectionState::Reconnected))
                        }
                        async_nats::Event::LameDuckMode => Some(InternalStatus::Connection(
                            NatsConnectionState::LameDuckMode,
                        )),
                        async_nats::Event::ClientError(_)
                        | async_nats::Event::ServerError(_)
                        | async_nats::Event::SlowConsumer(_) => {
                            Some(InternalStatus::Error("nats asynchronous client error"))
                        }
                        _ => None,
                    };
                    if let Some(status) = status {
                        let _ = tx.send(status);
                    }
                }
            });

        options = match auth {
            NatsAuth::CredentialsFile(path) => options
                .credentials_file(path)
                .await
                .map_err(|_| nats_error("could not load NATS credentials file"))?,
            NatsAuth::UserPassword { username, password } => {
                options.user_and_password(username, password.expose())
            }
        };

        let client = options
            .connect(server)
            .await
            .map_err(|_| nats_error("connection failed"))?;

        Ok(NatsPositionClient { client, status_tx })
    }
}

#[derive(Clone)]
pub struct NatsPositionClient {
    client: async_nats::Client,
    status_tx: broadcast::Sender<InternalStatus>,
}

impl fmt::Debug for NatsPositionClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NatsPositionClient(<redacted connection>)")
    }
}

impl NatsPositionClient {
    pub fn builder() -> NatsPositionClientBuilder {
        NatsPositionClientBuilder::default()
    }

    pub async fn subscribe_positions(&self, login: i64) -> Result<PositionSubscription> {
        let subject = position_subject(login)?;
        let status_rx = self.status_tx.subscribe();
        let subscriber = self
            .client
            .subscribe(subject.clone())
            .await
            .map_err(|_| nats_error("position subscription failed"))?;
        self.client
            .flush()
            .await
            .map_err(|_| nats_error("position subscription flush failed"))?;

        Ok(PositionSubscription {
            login,
            subject,
            subscriber,
            status_rx: Some(status_rx),
            pending: initial_items(),
        })
    }

    pub async fn drain(&self) -> Result<()> {
        self.client
            .drain()
            .await
            .map_err(|_| nats_error("connection drain failed"))
    }
}

pub struct PositionSubscription {
    login: i64,
    subject: String,
    subscriber: async_nats::Subscriber,
    status_rx: Option<broadcast::Receiver<InternalStatus>>,
    pending: VecDeque<PositionStreamItem>,
}

impl PositionSubscription {
    pub fn login(&self) -> i64 {
        self.login
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub async fn recv(&mut self) -> Option<PositionStreamItem> {
        loop {
            if let Some(item) = self.pending.pop_front() {
                return Some(item);
            }

            tokio::select! {
                biased;
                status = recv_status(&mut self.status_rx), if self.status_rx.is_some() => {
                    match status {
                        Some(Ok(status)) => return Some(map_status(&mut self.pending, status)),
                        Some(Err(broadcast::error::RecvError::Lagged(_))) => {
                            return Some(PositionStreamItem::ReconcileRequired(
                                ReconcileReason::StatusEventsLagged,
                            ));
                        }
                        Some(Err(broadcast::error::RecvError::Closed)) | None => {
                            self.status_rx = None;
                        }
                    }
                }
                message = self.subscriber.next() => {
                    let message = message?;
                    return Some(self.map_message(message));
                }
            }
        }
    }

    pub async fn unsubscribe(mut self) -> Result<()> {
        self.subscriber
            .unsubscribe()
            .await
            .map_err(|_| nats_error("position unsubscribe failed"))
    }

    fn map_message(&mut self, message: async_nats::Message) -> PositionStreamItem {
        let actual_subject = message.subject.to_string();
        process_message(
            self.login,
            &self.subject,
            &actual_subject,
            message.payload.as_ref(),
            &mut self.pending,
        )
    }
}

fn map_status(
    pending: &mut VecDeque<PositionStreamItem>,
    status: InternalStatus,
) -> PositionStreamItem {
    match status {
        InternalStatus::Connection(NatsConnectionState::Reconnected) => {
            pending.push_back(PositionStreamItem::ReconcileRequired(
                ReconcileReason::Reconnected,
            ));
            PositionStreamItem::Connection(NatsConnectionState::Reconnected)
        }
        InternalStatus::Connection(state) => PositionStreamItem::Connection(state),
        InternalStatus::Error(message) => {
            pending.push_back(PositionStreamItem::ReconcileRequired(
                ReconcileReason::ConnectionError,
            ));
            PositionStreamItem::TransportError {
                message: message.to_string(),
            }
        }
    }
}

fn initial_items() -> VecDeque<PositionStreamItem> {
    VecDeque::from([
        PositionStreamItem::Connection(NatsConnectionState::Connected),
        PositionStreamItem::ReconcileRequired(ReconcileReason::Bootstrap),
    ])
}

fn process_message(
    login: i64,
    expected_subject: &str,
    actual_subject: &str,
    payload: &[u8],
    pending: &mut VecDeque<PositionStreamItem>,
) -> PositionStreamItem {
    let result = if actual_subject != expected_subject {
        Err("message subject did not match subscription".to_string())
    } else {
        parse_position_event(login, expected_subject, payload).map(PositionStreamItem::Event)
    };
    match result {
        Ok(event) => event,
        Err(reason) => {
            pending.push_back(PositionStreamItem::ReconcileRequired(
                ReconcileReason::InvalidPayload,
            ));
            PositionStreamItem::InvalidPayload {
                subject: actual_subject.to_string(),
                reason,
            }
        }
    }
}

async fn recv_status(
    receiver: &mut Option<broadcast::Receiver<InternalStatus>>,
) -> Option<std::result::Result<InternalStatus, broadcast::error::RecvError>> {
    Some(receiver.as_mut()?.recv().await)
}

fn nats_error(message: impl Into<String>) -> Rtx5Error {
    Rtx5Error::NatsTransport {
        message: message.into(),
    }
}

fn position_subject(login: i64) -> Result<String> {
    if login <= 0 {
        return Err(Rtx5Error::InvalidInput(
            "login must be a positive integer".to_string(),
        ));
    }
    Ok(format!("rtx5.positions.{login}"))
}

fn validate_auth(auth: &NatsAuth) -> Result<()> {
    match auth {
        NatsAuth::CredentialsFile(path) if path.as_os_str().is_empty() => Err(
            Rtx5Error::InvalidInput("nats credentials-file path must not be empty".to_string()),
        ),
        NatsAuth::UserPassword { username, .. } if username.is_empty() => Err(
            Rtx5Error::InvalidInput("nats username must not be empty".to_string()),
        ),
        _ => Ok(()),
    }
}

fn validate_client_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 128
        || !name.is_ascii()
        || name.bytes().any(|b| b.is_ascii_control())
    {
        return Err(Rtx5Error::InvalidInput(
            "nats client name must be 1-128 non-control ASCII bytes".to_string(),
        ));
    }
    Ok(())
}

fn validate_server(server: &str, allow_insecure_loopback: bool) -> Result<()> {
    if server.is_empty()
        || server.bytes().any(|byte| byte.is_ascii_whitespace())
        || server.contains(',')
    {
        return Err(Rtx5Error::InvalidInput(
            "exactly one NATS server URL is required".to_string(),
        ));
    }
    let parsed = url::Url::parse(server)
        .map_err(|_| Rtx5Error::InvalidInput("invalid NATS server URL".to_string()))?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(Rtx5Error::InvalidInput(
            "NATS server URL must not contain userinfo, query, or fragment".to_string(),
        ));
    }
    match parsed.scheme() {
        "tls" => Ok(()),
        "nats" if allow_insecure_loopback && is_loopback_host(parsed.host_str()) => Ok(()),
        "nats" => Err(Rtx5Error::InvalidInput(
            "plaintext NATS requires explicit loopback opt-in".to_string(),
        )),
        _ => Err(Rtx5Error::InvalidInput(
            "NATS server URL must use tls:// (or explicit loopback nats://)".to_string(),
        )),
    }
}

fn is_loopback_host(host: Option<&str>) -> bool {
    match host {
        Some(host) if host.eq_ignore_ascii_case("localhost") => true,
        Some(host) => host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback()),
        None => false,
    }
}

fn parse_position_event(
    login: i64,
    subject: &str,
    bytes: &[u8],
) -> std::result::Result<PositionEvent, String> {
    let payload: Value =
        serde_json::from_slice(bytes).map_err(|_| "payload is not valid JSON".to_string())?;
    let object = payload
        .as_object()
        .ok_or_else(|| "payload root must be an object".to_string())?;
    validate_payload_identity(object, login)?;
    let event_type = non_empty_string(object.get("type"))
        .or_else(|| non_empty_string(object.get("action")))
        .map(str::to_string);
    Ok(PositionEvent {
        login,
        subject: subject.to_string(),
        event_type,
        payload,
    })
}

fn validate_payload_identity(
    object: &Map<String, Value>,
    expected: i64,
) -> std::result::Result<(), String> {
    validate_object_identity(object, expected)?;
    if let Some(data) = object.get("data") {
        if let Some(data_object) = data.as_object() {
            validate_object_identity(data_object, expected)?;
        } else if let Some(items) = data.as_array() {
            for item in items {
                if let Some(item_object) = item.as_object() {
                    validate_object_identity(item_object, expected)?;
                }
            }
        }
    }
    Ok(())
}

fn validate_object_identity(
    object: &Map<String, Value>,
    expected: i64,
) -> std::result::Result<(), String> {
    let mut identities = Vec::new();
    collect_identities(object, &mut identities);
    if identities.len() > 1 {
        return Err("payload contains duplicate account identity fields".to_string());
    }
    for value in identities {
        let actual = value.as_i64().filter(|actual| *actual > 0).ok_or_else(|| {
            "payload account identity must be a positive JSON integer".to_string()
        })?;
        if actual != expected {
            return Err("payload account identity did not match subscription".to_string());
        }
    }
    Ok(())
}

fn non_empty_string(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

fn collect_identities<'a>(object: &'a Map<String, Value>, output: &mut Vec<&'a Value>) {
    for (key, value) in object {
        if key.eq_ignore_ascii_case("login") || key.eq_ignore_ascii_case("account_login") {
            output.push(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::Duration;

    fn user_auth() -> NatsAuth {
        NatsAuth::UserPassword {
            username: "service".to_string(),
            password: NatsSecret::new("secret").unwrap(),
        }
    }

    #[test]
    fn subject_is_exact_and_only_accepts_positive_login() {
        assert_eq!(position_subject(42).unwrap(), "rtx5.positions.42");
        assert!(position_subject(0).is_err());
        assert!(position_subject(-1).is_err());
    }

    #[test]
    fn builder_validation_is_secure_by_default() {
        assert!(matches!(
            validate_server("tls://nats.example:4222", false),
            Ok(())
        ));
        for invalid in [
            "nats://nats.example:4222",
            "nats://127.0.0.1:4222",
            "tls://user:pass@nats.example:4222",
            "tls://nats.example:4222?q=secret",
            "tls://nats.example:4222#fragment",
            "tls://one:4222,tls://two:4222",
            "tls://one:4222 tls://two:4222",
            "http://nats.example:4222",
        ] {
            assert!(
                validate_server(invalid, false).is_err(),
                "accepted {invalid}"
            );
        }
        for loopback in [
            "nats://localhost:4222",
            "nats://127.0.0.1:4222",
            "nats://127.99.1.2:4222",
            "nats://[::1]:4222",
        ] {
            assert!(
                validate_server(loopback, true).is_ok(),
                "rejected {loopback}"
            );
        }
        assert!(validate_server("nats://10.0.0.1:4222", true).is_err());
    }

    #[tokio::test]
    async fn missing_builder_config_fails_before_io() {
        assert!(matches!(
            NatsPositionClient::builder().connect().await,
            Err(Rtx5Error::MissingConfig("nats_server"))
        ));
        assert!(matches!(
            NatsPositionClient::builder()
                .server("tls://nats.example:4222")
                .connect()
                .await,
            Err(Rtx5Error::MissingConfig("nats_auth"))
        ));
    }

    #[test]
    fn auth_and_debug_output_redact_secrets_and_identity() {
        let sentinel_user = "SENTINEL_USERNAME";
        let sentinel_password = "SENTINEL_PASSWORD";
        let auth = NatsAuth::UserPassword {
            username: sentinel_user.to_string(),
            password: NatsSecret::new(sentinel_password).unwrap(),
        };
        let shown = format!("{auth:?}");
        assert!(!shown.contains(sentinel_user));
        assert!(!shown.contains(sentinel_password));
        let builder = NatsPositionClient::builder()
            .server("tls://SENTINEL_SERVER@nats.example:4222?q=SENTINEL_QUERY")
            .auth(auth);
        let shown = format!("{builder:?}");
        assert!(!shown.contains(sentinel_user));
        assert!(!shown.contains(sentinel_password));
        assert!(!shown.contains("SENTINEL_SERVER"));
        assert!(!shown.contains("SENTINEL_QUERY"));
        assert!(
            !format!("{:?}", NatsSecret::new(sentinel_password).unwrap())
                .contains(sentinel_password)
        );
        assert!(validate_auth(&NatsAuth::CredentialsFile(PathBuf::new())).is_err());
        assert!(
            validate_auth(&NatsAuth::UserPassword {
                username: String::new(),
                password: NatsSecret::new("x").unwrap(),
            })
            .is_err()
        );
        assert!(NatsSecret::new("").is_err());
        let _ = user_auth();
    }

    #[test]
    fn client_name_validation_is_bounded_ascii() {
        assert!(validate_client_name("crm-backend").is_ok());
        assert!(validate_client_name("").is_err());
        assert!(validate_client_name(&"a".repeat(129)).is_err());
        assert!(validate_client_name("bad\nname").is_err());
        assert!(validate_client_name("unicode-\u{00e9}").is_err());
    }

    #[test]
    fn parses_heterogeneous_events_without_schema_coercion() {
        for (json, expected_type) in [
            (
                r#"{"type":"position_opened","data":{"ticket":1,"new_field":"kept"}}"#,
                Some("position_opened"),
            ),
            (
                r#"{"type":"position_closed","data":{"ticket":1,"profit":"1.25"}}"#,
                Some("position_closed"),
            ),
            (
                r#"{"type":"position_update","data":[{"ticket":1},{"ticket":2}]}"#,
                Some("position_update"),
            ),
            (
                r#"{"type":"future_event","unknown":{"nested":true}}"#,
                Some("future_event"),
            ),
            (
                r#"{"action":"legacy_action","ticket":1}"#,
                Some("legacy_action"),
            ),
            (r#"{"ticket":1}"#, None),
        ] {
            let event = parse_position_event(42, "rtx5.positions.42", json.as_bytes()).unwrap();
            assert_eq!(event.event_type.as_deref(), expected_type);
            assert_eq!(event.payload, serde_json::from_str::<Value>(json).unwrap());
        }
    }

    #[test]
    fn validates_all_supported_payload_identity_locations() {
        for valid in [
            r#"{"login":42}"#,
            r#"{"data":{"account_login":42}}"#,
            r#"{"data":[{"account_login":42}]}"#,
            r#"{"login":42,"data":{"account_login":42}}"#,
            r#"{"data":[{"account_login":42},{"login":42}]}"#,
            r#"{"type":"position_opened","data":{"ticket":1}}"#,
        ] {
            assert!(parse_position_event(42, "rtx5.positions.42", valid.as_bytes()).is_ok());
        }
        for invalid in [
            r#"{"login":7}"#,
            r#"{"data":{"account_login":7}}"#,
            r#"{"data":[{"account_login":7}]}"#,
            r#"{"login":42,"data":{"account_login":7}}"#,
            r#"{"Login":42,"LOGIN":42}"#,
            r#"{"login":"42"}"#,
            r#"{"login":42.0}"#,
            r#"{"login":0}"#,
        ] {
            assert!(
                parse_position_event(42, "rtx5.positions.42", invalid.as_bytes()).is_err(),
                "accepted {invalid}"
            );
        }
    }

    #[test]
    fn rejects_malformed_or_non_object_payloads() {
        for invalid in [b"{".as_slice(), b"[]", b"null", b"\"text\""] {
            assert!(parse_position_event(42, "rtx5.positions.42", invalid).is_err());
        }
    }

    #[test]
    fn bad_subject_or_payload_is_rejected_then_reconciled() {
        for (actual_subject, payload) in [
            ("rtx5.positions.7", br#"{"login":42}"#.as_slice()),
            ("rtx5.positions.42", b"not-json".as_slice()),
            ("rtx5.positions.42", br#"{"login":7}"#.as_slice()),
        ] {
            let mut pending = VecDeque::new();
            let item = process_message(
                42,
                "rtx5.positions.42",
                actual_subject,
                payload,
                &mut pending,
            );
            assert!(matches!(item, PositionStreamItem::InvalidPayload { .. }));
            assert_eq!(
                pending.pop_front(),
                Some(PositionStreamItem::ReconcileRequired(
                    ReconcileReason::InvalidPayload
                ))
            );
        }
    }

    #[test]
    fn status_pairs_reconnect_and_errors_with_reconciliation() {
        let mut pending = VecDeque::new();
        assert_eq!(
            map_status(
                &mut pending,
                InternalStatus::Connection(NatsConnectionState::Disconnected)
            ),
            PositionStreamItem::Connection(NatsConnectionState::Disconnected)
        );
        assert_eq!(
            map_status(
                &mut pending,
                InternalStatus::Connection(NatsConnectionState::LameDuckMode)
            ),
            PositionStreamItem::Connection(NatsConnectionState::LameDuckMode)
        );
        let item = map_status(
            &mut pending,
            InternalStatus::Connection(NatsConnectionState::Reconnected),
        );
        assert_eq!(
            item,
            PositionStreamItem::Connection(NatsConnectionState::Reconnected)
        );
        assert_eq!(
            pending.pop_back(),
            Some(PositionStreamItem::ReconcileRequired(
                ReconcileReason::Reconnected
            ))
        );
        let item = map_status(&mut pending, InternalStatus::Error("safe error"));
        assert_eq!(
            item,
            PositionStreamItem::TransportError {
                message: "safe error".to_string()
            }
        );
        assert_eq!(
            pending.pop_back(),
            Some(PositionStreamItem::ReconcileRequired(
                ReconcileReason::ConnectionError
            ))
        );
    }

    #[test]
    fn initial_items_require_snapshot_before_live_processing() {
        assert_eq!(
            initial_items(),
            VecDeque::from([
                PositionStreamItem::Connection(NatsConnectionState::Connected),
                PositionStreamItem::ReconcileRequired(ReconcileReason::Bootstrap),
            ])
        );
    }

    #[tokio::test]
    async fn core_subscription_receives_exact_account_event_and_unsubscribes() {
        let (server, _thread) = spawn_core_nats_server();
        let client = NatsPositionClient::builder()
            .server(server)
            .auth(user_auth())
            .allow_insecure_loopback(true)
            .connect()
            .await
            .unwrap();
        let mut subscription = client.subscribe_positions(42).await.unwrap();
        assert_eq!(subscription.login(), 42);
        assert_eq!(subscription.subject(), "rtx5.positions.42");
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), subscription.recv())
                .await
                .unwrap(),
            Some(PositionStreamItem::Connection(
                NatsConnectionState::Connected
            ))
        );
        assert_eq!(
            subscription.recv().await,
            Some(PositionStreamItem::ReconcileRequired(
                ReconcileReason::Bootstrap
            ))
        );
        let live = tokio::time::timeout(Duration::from_secs(2), subscription.recv())
            .await
            .unwrap()
            .unwrap();
        match live {
            PositionStreamItem::Event(event) => {
                assert_eq!(event.login, 42);
                assert_eq!(event.event_type.as_deref(), Some("position_opened"));
                assert_eq!(event.payload["data"]["ticket"], 1001);
            }
            other => panic!("expected position event, got {other:?}"),
        }
        subscription.unsubscribe().await.unwrap();
        client.drain().await.unwrap();
    }

    #[tokio::test]
    async fn broadcast_lag_is_detectable_for_reconciliation() {
        let (tx, mut rx) = broadcast::channel(2);
        for _ in 0..3 {
            tx.send(InternalStatus::Connection(
                NatsConnectionState::Disconnected,
            ))
            .unwrap();
        }
        assert!(matches!(
            rx.recv().await,
            Err(broadcast::error::RecvError::Lagged(_))
        ));
    }

    fn spawn_core_nats_server() -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            write!(
                stream,
                "INFO {{\"server_id\":\"test\",\"server_name\":\"test\",\"version\":\"2.10.0\",\"proto\":1,\"host\":\"127.0.0.1\",\"port\":{},\"auth_required\":false,\"tls_required\":false,\"max_payload\":1048576}}\r\n",
                address.port()
            )
            .unwrap();
            stream.flush().unwrap();
            serve_core_protocol(stream);
        });
        (format!("nats://{address}"), handle)
    }

    fn serve_core_protocol(stream: TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut sent = false;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() || line.is_empty() {
                break;
            }
            if line.starts_with("PING") {
                writer.write_all(b"PONG\r\n").unwrap();
                writer.flush().unwrap();
            } else if line.starts_with("SUB rtx5.positions.42 ") && !sent {
                let sid = line.split_whitespace().last().unwrap();
                let payload =
                    br#"{"type":"position_opened","data":{"account_login":42,"ticket":1001}}"#;
                write!(writer, "MSG rtx5.positions.42 {sid} {}\r\n", payload.len()).unwrap();
                writer.write_all(payload).unwrap();
                writer.write_all(b"\r\n").unwrap();
                writer.flush().unwrap();
                sent = true;
            }
        }
    }
}
