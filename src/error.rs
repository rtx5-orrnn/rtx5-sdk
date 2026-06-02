use thiserror::Error;

pub type Result<T> = std::result::Result<T, Rtx5Error>;

#[derive(Debug, Error)]
pub enum Rtx5Error {
    #[error("invalid base url: {0}")]
    InvalidBaseUrl(#[from] url::ParseError),

    #[error("http transport error: {0}")]
    Transport(#[from] reqwest::Error),

    #[error("api request failed with status {status}: {body}")]
    Api {
        status: reqwest::StatusCode,
        body: String,
    },

    #[error("manager session is not connected; call connect() first")]
    NotConnected,

    #[error("missing required config: {0}")]
    MissingConfig(&'static str),

    #[error("auth response did not contain a token: {0}")]
    MissingToken(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),
}
