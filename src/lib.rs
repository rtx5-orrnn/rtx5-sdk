//! Rust SDK for broker CRM integrations with RTX5 Manager APIs.
//!
//! The SDK connects to RTX5 with broker-scoped manager credentials and exposes
//! account, group, symbol, market-data, trading, finance, and report helpers.

mod client;
mod error;
mod modules;
#[cfg(feature = "nats")]
pub mod nats;
mod types;

pub use client::{RetryPolicy, Rtx5Client, Rtx5ClientBuilder, Session};
pub use error::{Result, Rtx5Error};
pub use modules::{
    AccountControlsApi, AccountsApi, AuthApi, FinanceApi, GroupsApi, MarketDataApi, RawApi,
    ReportsApi, SymbolsApi, TradingApi, UsersApi,
};
#[cfg(feature = "nats")]
pub use nats::{
    NatsAuth, NatsConnectionState, NatsPositionClient, NatsPositionClientBuilder, NatsSecret,
    PositionEvent, PositionStreamItem, PositionSubscription, ReconcileReason,
};
pub use types::*;
