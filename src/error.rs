use thiserror::Error;

pub type Result<T> = std::result::Result<T, Rtx5Error>;

#[derive(Debug, Error)]
pub enum Rtx5Error {
    #[error("invalid base url: {0}")]
    InvalidBaseUrl(#[from] url::ParseError),

    #[error("http transport error: {0}")]
    Transport(#[from] reqwest::Error),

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

    #[error("manager session is not connected; call connect() first")]
    NotConnected,

    #[error("missing required config: {0}")]
    MissingConfig(&'static str),

    #[error("auth response did not contain a token")]
    MissingToken,

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error(
        "insecure base url: {0} is plaintext http; pass a https url or call \
         allow_insecure_http(true) to opt in (only safe on loopback/VPN)"
    )]
    InsecureBaseUrl(String),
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
    }

    // deploy-sdk-17: api_body is None for non-Api variants.
    #[test]
    fn api_body_none_for_other_variants() {
        assert_eq!(Rtx5Error::NotConnected.api_body(), None);
        assert_eq!(Rtx5Error::MissingToken.api_body(), None);
    }
}
