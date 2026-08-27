//! Rust SDK for broker CRM integrations with RTX5 Manager APIs.
//!
//! The SDK connects to RTX5 with broker-scoped manager credentials and exposes
//! account, group, symbol, market-data, trading, finance, and report helpers.

mod client;
mod error;
#[cfg(feature = "feed")]
mod feed;
#[cfg(feature = "gateway-ws")]
mod gateway_ws;
mod modules;
#[cfg(feature = "nats")]
pub mod nats;
mod types;
#[cfg(feature = "websocket-v1")]
mod websocket_protocol;
#[cfg(feature = "websocket-v1")]
mod websocket_transport;

pub use client::{RetryPolicy, Rtx5Client, Rtx5ClientBuilder, Session};
pub use error::{Result, Rtx5Error};
#[cfg(feature = "feed")]
pub use feed::{FeedClient, FeedClientBuilder, FeedMessage};
#[cfg(feature = "gateway-ws")]
pub use gateway_ws::{GatewayChannel, GatewayMessage, GatewayStream, GatewayStreamBuilder};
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
#[cfg(feature = "websocket-v1")]
pub use websocket_protocol::{
    WebSocketAccountStream, WebSocketConnectionState, WebSocketEvent, WebSocketEventData,
    WebSocketHeartbeat, WebSocketLimits, WebSocketProtocolError, WebSocketProtocolErrorCode,
    WebSocketReconcileReason, WebSocketReconcileRequired, WebSocketScope, WebSocketStreamItem,
    WebSocketSubscriptionAck,
};
#[cfg(feature = "websocket-v1")]
pub use websocket_transport::{
    WebSocketReconnectPolicy, WebSocketSubscription, WebSocketV1Client, WebSocketV1ClientBuilder,
};
