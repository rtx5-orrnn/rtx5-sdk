use std::fmt;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Rtx5Error>;

#[derive(Error)]
pub enum Rtx5Error {
    #[error("invalid base url: {0}")]
    InvalidBaseUrl(#[from] url::ParseError),

    #[error("http transport error: {0}")]
    Transport(#[source] reqwest::Error),

    /// A non-2xx response from the broker backend.
    ///
    /// `Display` deliberately does NOT include `body`: the raw server response can
    /// carry tokens/PII (SECURITY.md: do not log secrets), and `Rtx5Error` is
    /// commonly fed straight into a logger. The status code is shown; the body is
    /// retained on the field for programmatic inspection via [`Rtx5Error::api_body`]
    /// but is never auto-rendered (deploy-sdk-17).
    #[error("api request failed with status {status} (response body redacted; {} bytes)", body.len())]
    Api {
        status: reqwest::StatusCode,
        body: String,
    },

    #[error("response body exceeds configured limit of {limit} bytes")]
    ResponseTooLarge {
        limit: usize,
        content_length: Option<u64>,
    },

    #[error("response body is not valid UTF-8")]
    ResponseDecode,

    #[error("response body did not match the expected {model} schema")]
    ResponseSchema {
        model: &'static str,
        #[source]
        source: serde_json::Error,
    },

    #[error("manager session is not connected; call connect() first")]
    NotConnected,

    #[error("missing required config: {0}")]
    MissingConfig(&'static str),

    #[error("auth response did not contain a token")]
    MissingToken,

    #[error("authentication expired; call connect() explicitly")]
    AuthenticationExpired,

    #[error("operation {operation} has no proven secure manager transport")]
    UnsupportedSecureTransport { operation: &'static str },

    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// A WebSocket v1 I/O failure. Transport details are deliberately omitted:
    /// underlying clients can retain request URLs, headers, or peer-provided text.
    #[cfg(any(feature = "websocket-v1", feature = "feed", feature = "gateway-ws"))]
    #[error("websocket transport failed (details redacted)")]
    WebSocketTransport,

    /// A rejected or failed WebSocket v1 HTTP upgrade.
    ///
    /// Only the status code is retained because upgrade headers and bodies can
    /// contain cookies or diagnostic data supplied by an untrusted peer.
    #[cfg(any(feature = "websocket-v1", feature = "feed", feature = "gateway-ws"))]
    #[error("websocket upgrade failed{status}", status = status.map(|value| format!(" with status {value}")).unwrap_or_default())]
    WebSocketUpgrade { status: Option<u16> },

    /// A WebSocket v1 message violated the documented protocol contract.
    #[cfg(feature = "websocket-v1")]
    #[error("websocket protocol error: {code}")]
    WebSocketProtocol {
        code: crate::websocket_protocol::WebSocketProtocolErrorCode,
    },

    /// A WebSocket v1 peer closed the connection.
    ///
    /// The close reason is intentionally not retained: it is peer-controlled
    /// text and must never be surfaced through SDK logs.
    #[cfg(any(feature = "websocket-v1", feature = "feed", feature = "gateway-ws"))]
    #[error("websocket closed{code}", code = code.map(|value| format!(" with code {value}")).unwrap_or_default())]
    WebSocketClosed { code: Option<u16> },

    #[cfg(feature = "nats")]
    #[error("nats transport error: {message}")]
    NatsTransport { message: String },

    #[error(
        "insecure base url: {0} is plaintext http; pass a https url or call \
         allow_insecure_http(true) to opt in (only safe on loopback/VPN)"
    )]
    InsecureBaseUrl(String),
}

impl From<reqwest::Error> for Rtx5Error {
    fn from(error: reqwest::Error) -> Self {
        // Reqwest attaches the full request URL to transport errors. Legacy RTX5
        // endpoints can carry passwords in their query string, so discard the URL
        // while preserving the underlying error and its classifiers/source chain.
        Self::Transport(error.without_url())
    }
}

impl fmt::Debug for Rtx5Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBaseUrl(error) => f.debug_tuple("InvalidBaseUrl").field(error).finish(),
            Self::Transport(error) => f.debug_tuple("Transport").field(error).finish(),
            Self::Api { status, body } => f
                .debug_struct("Api")
                .field("status", status)
                .field("body", &format_args!("<redacted: {} bytes>", body.len()))
                .finish(),
            Self::ResponseTooLarge {
                limit,
                content_length,
            } => f
                .debug_struct("ResponseTooLarge")
                .field("limit", limit)
                .field("content_length", content_length)
                .finish(),
            Self::ResponseDecode => f.write_str("ResponseDecode"),
            Self::ResponseSchema { model, source } => f
                .debug_struct("ResponseSchema")
                .field("model", model)
                .field("source", source)
                .finish(),
            Self::NotConnected => f.write_str("NotConnected"),
            Self::MissingConfig(name) => f.debug_tuple("MissingConfig").field(name).finish(),
            Self::MissingToken => f.write_str("MissingToken"),
            Self::AuthenticationExpired => f.write_str("AuthenticationExpired"),
            Self::UnsupportedSecureTransport { operation } => f
                .debug_struct("UnsupportedSecureTransport")
                .field("operation", operation)
                .finish(),
            Self::InvalidInput(message) => f.debug_tuple("InvalidInput").field(message).finish(),
            #[cfg(any(feature = "websocket-v1", feature = "feed", feature = "gateway-ws"))]
            Self::WebSocketTransport => f.write_str("WebSocketTransport(<redacted>)"),
            #[cfg(any(feature = "websocket-v1", feature = "feed", feature = "gateway-ws"))]
            Self::WebSocketUpgrade { status } => f
                .debug_struct("WebSocketUpgrade")
                .field("status", status)
                .finish(),
            #[cfg(feature = "websocket-v1")]
            Self::WebSocketProtocol { code } => f
                .debug_struct("WebSocketProtocol")
                .field("code", code)
                .finish(),
            #[cfg(any(feature = "websocket-v1", feature = "feed", feature = "gateway-ws"))]
            Self::WebSocketClosed { code } => f
                .debug_struct("WebSocketClosed")
                .field("code", code)
                .finish(),
            #[cfg(feature = "nats")]
            Self::NatsTransport { message } => f
                .debug_struct("NatsTransport")
                .field("message", message)
                .finish(),
            Self::InsecureBaseUrl(url) => f.debug_tuple("InsecureBaseUrl").field(url).finish(),
        }
    }
}

impl Rtx5Error {
    /// The raw response body of an [`Rtx5Error::Api`] error, if any.
    ///
    /// Provided for callers that must inspect the body programmatically. It is
    /// intentionally NOT part of `Display` (which redacts it), so logging the error
    /// never leaks tokens/PII; a caller that opts to surface this string is
    /// responsible for its own redaction (deploy-sdk-17).
    pub fn api_body(&self) -> Option<&str> {
        match self {
            Rtx5Error::Api { body, .. } => Some(body.as_str()),
            _ => None,
        }
    }

    /// Parse the standard manager API error envelope without exposing it through
    /// `Display` or `Debug`.
    pub fn parsed_api_body(&self) -> Option<crate::types::ApiErrorBody> {
        serde_json::from_str(self.api_body()?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // deploy-sdk-17: the Display of an Api error must NOT contain the raw server
    // body (which can hold tokens/PII); it shows only the status + a byte count.
    #[test]
    fn api_error_display_redacts_body() {
        let secret = "sess_token=eyJhbGciOi010.SECRETPAYLOAD; pii=alice@example.com";
        let err = Rtx5Error::Api {
            status: reqwest::StatusCode::UNAUTHORIZED,
            body: secret.to_string(),
        };
        let shown = err.to_string();
        assert!(
            !shown.contains("SECRETPAYLOAD"),
            "body must not leak into Display: {shown}"
        );
        assert!(
            !shown.contains("alice@example.com"),
            "PII must not leak into Display: {shown}"
        );
        assert!(shown.contains("401"), "status should be shown: {shown}");
        assert!(shown.contains("redacted"), "must signal redaction: {shown}");
        // The body is still reachable programmatically for callers that need it.
        assert_eq!(err.api_body(), Some(secret));
        assert!(!format!("{err:?}").contains(secret));
    }

    // deploy-sdk-17: api_body is None for non-Api variants.
    #[test]
    fn api_body_none_for_other_variants() {
        assert_eq!(Rtx5Error::NotConnected.api_body(), None);
        assert_eq!(Rtx5Error::MissingToken.api_body(), None);
    }

    #[cfg(feature = "websocket-v1")]
    #[test]
    fn websocket_errors_are_typed_and_never_render_peer_data() {
        let errors = [
            Rtx5Error::WebSocketTransport,
            Rtx5Error::WebSocketUpgrade { status: Some(503) },
            Rtx5Error::WebSocketProtocol {
                code: crate::WebSocketProtocolErrorCode::InvalidEnvelope,
            },
            Rtx5Error::WebSocketClosed { code: Some(4403) },
        ];
        for error in errors {
            let display = error.to_string();
            let debug = format!("{error:?}");
            assert!(!display.contains("token="));
            assert!(!debug.contains("token="));
            assert!(!display.contains("Set-Cookie"));
            assert!(!debug.contains("Set-Cookie"));
        }
    }
}
