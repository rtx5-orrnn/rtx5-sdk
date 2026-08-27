//! Typed wire model for the draft Manager WebSocket v1 reconcile protocol.
//!
//! This module deliberately contains no socket, cookie, header, or URL access.

use crate::types::DecimalValue;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

pub const WS_INCOMING_MESSAGE_BYTES: u64 = 65_536;
pub const WS_OUTGOING_EVENT_BYTES: u64 = 1_048_576;
pub const WS_OUTBOUND_QUEUE_MESSAGES: u64 = 256;
pub const WS_PING_INTERVAL_MS: u64 = 30_000;
pub const WS_READ_TIMEOUT_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebSocketAccountStream {
    Positions,
    Deals,
    Account,
}

impl WebSocketAccountStream {
    fn as_str(self) -> &'static str {
        match self {
            Self::Positions => "positions",
            Self::Deals => "deals",
            Self::Account => "account",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebSocketScope {
    Account {
        stream: WebSocketAccountStream,
        account_login: i64,
    },
    Ticks {
        symbols: Vec<String>,
    },
}

impl WebSocketScope {
    pub fn account(
        stream: WebSocketAccountStream,
        account_login: i64,
    ) -> Result<Self, WebSocketProtocolErrorCode> {
        if account_login <= 0 {
            return Err(WebSocketProtocolErrorCode::ScopeMismatch);
        }
        Ok(Self::Account {
            stream,
            account_login,
        })
    }

    pub fn ticks<I, S>(symbols: I) -> Result<Self, WebSocketProtocolErrorCode>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut normalized = Vec::new();
        let mut unique = BTreeSet::new();
        for symbol in symbols {
            let symbol = symbol.into().to_ascii_uppercase();
            if !valid_symbol(&symbol) || !unique.insert(symbol.clone()) {
                return Err(WebSocketProtocolErrorCode::ScopeMismatch);
            }
            normalized.push(symbol);
        }
        if normalized.is_empty() || normalized.len() > 100 {
            return Err(WebSocketProtocolErrorCode::ScopeMismatch);
        }
        Ok(Self::Ticks {
            symbols: normalized,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebSocketReconcileReason {
    InitialConnect,
    Reconnect,
    NatsReconnect,
    ConsumerLag,
    ProtocolError,
    UnknownEvent,
    ServerRestart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebSocketConnectionState {
    Disconnected,
    Reconnected,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebSocketProtocolErrorCode {
    InvalidFrame,
    MessageTooLarge,
    UnsupportedMessage,
    SessionExpired,
    SessionRevoked,
    OriginDenied,
    ScopeDenied,
    HeartbeatTimeout,
    ConsumerLag,
    ResumeUnavailable,
    DeliveryGap,
    UnsupportedSchema,
    UnsupportedProtocol,
    NatsUnavailable,
    ServerRestart,
    OutgoingEventTooLarge,
    InvalidCookieContract,
    InvalidOrigin,
    InvalidEnvelope,
    ScopeMismatch,
    SequenceViolation,
    CapabilityMismatch,
}

impl WebSocketProtocolErrorCode {
    /// Maps an RFC 6455/private server close code to the stable SDK error code.
    pub fn from_close_code(code: u16) -> Option<Self> {
        match code {
            1000 => None,
            4400 => Some(Self::InvalidFrame),
            4401 => Some(Self::SessionExpired),
            4403 => Some(Self::ScopeDenied),
            4408 => Some(Self::HeartbeatTimeout),
            4409 => Some(Self::ConsumerLag),
            4410 => Some(Self::ResumeUnavailable),
            4412 => Some(Self::UnsupportedProtocol),
            4503 => Some(Self::ServerRestart),
            _ => Some(Self::InvalidEnvelope),
        }
    }

    /// Returns whether the server contract permits bounded recovery for a close code.
    pub fn is_retryable_close_code(code: u16) -> bool {
        matches!(code, 4401 | 4408 | 4409 | 4410 | 4503)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSocketProtocolError {
    pub code: WebSocketProtocolErrorCode,
    pub retryable: bool,
    pub reconcile_required: bool,
    pub subscription_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebSocketDeliveryMode {
    Reconcile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSocketHeartbeat {
    pub ping_interval_ms: u64,
    pub read_timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSocketLimits {
    pub incoming_message_bytes: u64,
    pub outgoing_event_bytes: u64,
    pub outbound_queue_messages: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSocketSubscriptionAck {
    pub subscription_id: String,
    pub connection_generation: String,
    pub delivery_mode: WebSocketDeliveryMode,
    pub replay_supported: bool,
    pub sequence_supported: bool,
    pub heartbeat: WebSocketHeartbeat,
    pub limits: WebSocketLimits,
    pub additional: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSocketReconcileRequired {
    pub subscription_id: String,
    pub connection_generation: String,
    pub reason: WebSocketReconcileReason,
    pub scopes: Vec<WebSocketScope>,
    pub additional: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WebSocketStreamItem {
    SubscriptionAck(WebSocketSubscriptionAck),
    ReconcileRequired(WebSocketReconcileRequired),
    Event(Box<WebSocketEvent>),
    Connection(WebSocketConnectionState),
    ProtocolError(WebSocketProtocolError),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WebSocketEvent {
    pub schema_version: u8,
    pub subscription_id: String,
    pub connection_generation: String,
    pub delivery_sequence: u64,
    pub publisher_event_id: Option<String>,
    pub broker_id: String,
    pub account_login: Option<i64>,
    pub symbol: Option<String>,
    pub event_time: String,
    pub data: WebSocketEventData,
    pub additional: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebSocketSide {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WebSocketEventData {
    PositionOpened(PositionOpenedData),
    PositionUpdated(PositionUpdatedData),
    PositionClosed(PositionClosedData),
    PositionPartialClose(PositionPartialCloseData),
    PositionPnlUpdated(PositionPnlUpdatedData),
    DealCreated(DealCreatedData),
    AccountUpdated(AccountUpdatedData),
    Tick(TickData),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PositionOpenedData {
    pub snapshot: bool,
    pub position_ticket: u64,
    pub order_ticket: u64,
    pub side: WebSocketSide,
    pub volume: DecimalValue,
    pub price_open: DecimalValue,
    pub additional: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct PositionUpdatedData {
    pub snapshot: bool,
    pub position_ticket: u64,
    pub order_ticket: u64,
    pub side: WebSocketSide,
    pub volume: Option<DecimalValue>,
    pub opened_volume: Option<DecimalValue>,
    pub closed_volume: Option<DecimalValue>,
    pub price_open: Option<DecimalValue>,
    pub price_close: Option<DecimalValue>,
    pub price_current: Option<DecimalValue>,
    pub profit: Option<DecimalValue>,
    pub swap: Option<DecimalValue>,
    pub commission: Option<DecimalValue>,
    pub status: Option<String>,
    pub action: Option<String>,
    pub additional: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct PositionClosedData {
    pub snapshot: bool,
    pub position_ticket: u64,
    pub order_ticket: u64,
    pub side: WebSocketSide,
    pub price_close: Option<DecimalValue>,
    pub closed_volume: Option<DecimalValue>,
    pub profit: Option<DecimalValue>,
    pub status: Option<String>,
    pub action: Option<String>,
    pub additional: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct PositionPartialCloseData {
    pub snapshot: bool,
    pub position_ticket: u64,
    pub order_ticket: u64,
    pub side: WebSocketSide,
    pub closed_volume: DecimalValue,
    pub additional: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct PositionPnlUpdatedData {
    pub snapshot: bool,
    pub position_ticket: u64,
    pub price_current: DecimalValue,
    pub profit: DecimalValue,
    pub swap: Option<DecimalValue>,
    pub additional: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct DealCreatedData {
    pub snapshot: bool,
    pub deal_ticket: u64,
    pub order_ticket: u64,
    pub entry: String,
    pub action: String,
    pub side: WebSocketSide,
    pub volume: DecimalValue,
    pub price: DecimalValue,
    pub deal_time: String,
    pub additional: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct AccountUpdatedData {
    pub snapshot: bool,
    pub target_account_login: i64,
    pub balance: DecimalValue,
    pub equity: DecimalValue,
    pub margin: Option<DecimalValue>,
    pub free_margin: Option<DecimalValue>,
    pub margin_level: Option<DecimalValue>,
    pub credit: Option<DecimalValue>,
    pub additional: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct TickData {
    pub snapshot: bool,
    pub bid: DecimalValue,
    pub ask: DecimalValue,
    pub source: String,
    pub provider_time: String,
    pub additional: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SubscribeControl {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    stream: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    account_login: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    symbols: Option<Vec<String>>,
    delivery_mode: WebSocketDeliveryMode,
}

impl SubscribeControl {
    pub(crate) fn new(
        scope: &WebSocketScope,
        request_id: Option<String>,
    ) -> Result<Self, WebSocketProtocolErrorCode> {
        if request_id
            .as_deref()
            .is_some_and(|id| !valid_request_id(id))
        {
            return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
        }
        let (stream, account_login, symbols) = match scope {
            WebSocketScope::Account {
                stream,
                account_login,
            } if *account_login > 0 => (stream.as_str(), Some(*account_login), None),
            WebSocketScope::Ticks { symbols }
                if !symbols.is_empty()
                    && symbols.len() <= 100
                    && symbols.iter().all(|s| valid_symbol(s)) =>
            {
                ("ticks", None, Some(symbols.clone()))
            }
            _ => return Err(WebSocketProtocolErrorCode::ScopeMismatch),
        };
        Ok(Self {
            kind: "subscribe",
            request_id,
            stream,
            account_login,
            symbols,
            delivery_mode: WebSocketDeliveryMode::Reconcile,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct UnsubscribeControl {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    subscription_id: String,
}

impl UnsubscribeControl {
    pub(crate) fn new(
        subscription_id: String,
        request_id: Option<String>,
    ) -> Result<Self, WebSocketProtocolErrorCode> {
        if !valid_server_id(&subscription_id)
            || request_id
                .as_deref()
                .is_some_and(|id| !valid_request_id(id))
        {
            return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
        }
        Ok(Self {
            kind: "unsubscribe",
            request_id,
            subscription_id,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ParsedServerMessage {
    Ack(WebSocketSubscriptionAck),
    Reconcile(WebSocketReconcileRequired),
    Event(Box<WebSocketEvent>),
    Error(WebSocketProtocolError),
    Unsubscribed {
        subscription_id: String,
        connection_generation: String,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct ProtocolExpectation<'a> {
    pub scope: &'a WebSocketScope,
    pub subscription_id: Option<&'a str>,
    pub connection_generation: Option<&'a str>,
    pub broker_id: Option<&'a str>,
}

pub(crate) fn parse_server_message(
    text: &str,
    expected: ProtocolExpectation<'_>,
) -> Result<ParsedServerMessage, WebSocketProtocolErrorCode> {
    if text.len() > WS_OUTGOING_EVENT_BYTES as usize {
        return Err(WebSocketProtocolErrorCode::MessageTooLarge);
    }
    let mut object = serde_json::from_str::<Value>(text)
        .map_err(|_| WebSocketProtocolErrorCode::InvalidFrame)?
        .as_object()
        .cloned()
        .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)?;
    let kind = take_string(&mut object, "type")?;
    match kind.as_str() {
        "subscription_ack" => parse_ack(object).map(ParsedServerMessage::Ack),
        "reconcile_required" => {
            parse_reconcile(object, expected).map(ParsedServerMessage::Reconcile)
        }
        "error" => parse_error(object, expected).map(ParsedServerMessage::Error),
        "unsubscribed" => parse_unsubscribed(object, expected),
        "position_opened"
        | "position_updated"
        | "position_closed"
        | "position_partial_close"
        | "position_pnl_updated"
        | "deal_created"
        | "account_updated"
        | "tick" => parse_event(kind, object, expected)
            .map(Box::new)
            .map(ParsedServerMessage::Event),
        _ => Err(WebSocketProtocolErrorCode::UnsupportedMessage),
    }
}

fn parse_ack(
    mut o: Map<String, Value>,
) -> Result<WebSocketSubscriptionAck, WebSocketProtocolErrorCode> {
    schema(&mut o)?;
    let subscription_id = server_id(&mut o, "subscription_id")?;
    let connection_generation = server_id(&mut o, "connection_generation")?;
    if take_string(&mut o, "delivery_mode")? != "reconcile"
        || take_bool(&mut o, "replay_supported")?
        || take_bool(&mut o, "sequence_supported")?
    {
        return Err(WebSocketProtocolErrorCode::CapabilityMismatch);
    }
    let mut h = take_object(&mut o, "heartbeat")?;
    let heartbeat = WebSocketHeartbeat {
        ping_interval_ms: take_u64(&mut h, "ping_interval_ms")?,
        read_timeout_ms: take_u64(&mut h, "read_timeout_ms")?,
    };
    let mut l = take_object(&mut o, "limits")?;
    let limits = WebSocketLimits {
        incoming_message_bytes: take_u64(&mut l, "incoming_message_bytes")?,
        outgoing_event_bytes: take_u64(&mut l, "outgoing_event_bytes")?,
        outbound_queue_messages: take_u64(&mut l, "outbound_queue_messages")?,
    };
    if !h.is_empty()
        || !l.is_empty()
        || heartbeat.ping_interval_ms != WS_PING_INTERVAL_MS
        || heartbeat.read_timeout_ms != WS_READ_TIMEOUT_MS
        || limits.incoming_message_bytes != WS_INCOMING_MESSAGE_BYTES
        || limits.outgoing_event_bytes != WS_OUTGOING_EVENT_BYTES
        || limits.outbound_queue_messages != WS_OUTBOUND_QUEUE_MESSAGES
    {
        return Err(WebSocketProtocolErrorCode::CapabilityMismatch);
    }
    Ok(WebSocketSubscriptionAck {
        subscription_id,
        connection_generation,
        delivery_mode: WebSocketDeliveryMode::Reconcile,
        replay_supported: false,
        sequence_supported: false,
        heartbeat,
        limits,
        additional: into_btree(o),
    })
}

fn parse_reconcile(
    mut o: Map<String, Value>,
    e: ProtocolExpectation<'_>,
) -> Result<WebSocketReconcileRequired, WebSocketProtocolErrorCode> {
    schema(&mut o)?;
    let subscription_id = server_id(&mut o, "subscription_id")?;
    let connection_generation = server_id(&mut o, "connection_generation")?;
    match_expected(&subscription_id, e.subscription_id)?;
    match_expected(&connection_generation, e.connection_generation)?;
    let reason = serde_json::from_value(
        o.remove("reason")
            .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)?,
    )
    .map_err(|_| WebSocketProtocolErrorCode::InvalidEnvelope)?;
    let scopes = parse_scopes(
        o.remove("scopes")
            .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)?,
    )?;
    if scopes.iter().any(|scope| scope != e.scope) {
        return Err(WebSocketProtocolErrorCode::ScopeMismatch);
    }
    Ok(WebSocketReconcileRequired {
        subscription_id,
        connection_generation,
        reason,
        scopes,
        additional: into_btree(o),
    })
}

fn parse_event(
    kind: String,
    mut o: Map<String, Value>,
    e: ProtocolExpectation<'_>,
) -> Result<WebSocketEvent, WebSocketProtocolErrorCode> {
    validate_event_kind_scope(&kind, e.scope)?;
    schema(&mut o)?;
    let subscription_id = server_id(&mut o, "subscription_id")?;
    let connection_generation = server_id(&mut o, "connection_generation")?;
    match_expected(&subscription_id, e.subscription_id)?;
    match_expected(&connection_generation, e.connection_generation)?;
    let delivery_sequence = take_u64(&mut o, "delivery_sequence")?;
    if delivery_sequence == 0 {
        return Err(WebSocketProtocolErrorCode::SequenceViolation);
    }
    let publisher_event_id = optional_string(&mut o, "publisher_event_id")?;
    if publisher_event_id
        .as_deref()
        .is_some_and(|v| !valid_publisher_id(v))
    {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    if o.contains_key("event_id") || o.contains_key("sequence") {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    let broker_id = take_string(&mut o, "broker_id")?;
    if !valid_broker(&broker_id) || e.broker_id.is_some_and(|v| v != broker_id) {
        return Err(WebSocketProtocolErrorCode::ScopeMismatch);
    }
    let account_login = optional_i64(&mut o, "account_login")?;
    let symbol = optional_string(&mut o, "symbol")?;
    validate_envelope_scope(&kind, e.scope, account_login, symbol.as_deref())?;
    let event_time = take_timestamp(&mut o, "event_time")?;
    let data = parse_data(&kind, take_object(&mut o, "data")?)?;
    if let WebSocketEventData::AccountUpdated(account) = &data
        && account_login != Some(account.target_account_login)
    {
        return Err(WebSocketProtocolErrorCode::ScopeMismatch);
    }
    Ok(WebSocketEvent {
        schema_version: 1,
        subscription_id,
        connection_generation,
        delivery_sequence,
        publisher_event_id,
        broker_id,
        account_login,
        symbol,
        event_time,
        data,
        additional: into_btree(o),
    })
}

fn parse_data(
    kind: &str,
    mut d: Map<String, Value>,
) -> Result<WebSocketEventData, WebSocketProtocolErrorCode> {
    let snapshot = take_bool(&mut d, "snapshot")?;
    macro_rules! ticket {
        ($n:literal) => {{
            let v = take_u64(&mut d, $n)?;
            if v == 0 {
                return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
            }
            v
        }};
    }
    macro_rules! dec {
        ($n:literal) => {
            take_decimal(&mut d, $n)?
        };
    }
    macro_rules! optdec {
        ($n:literal) => {
            optional_decimal(&mut d, $n)?
        };
    }
    macro_rules! side {
        () => {
            serde_json::from_value(
                d.remove("side")
                    .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)?,
            )
            .map_err(|_| WebSocketProtocolErrorCode::InvalidEnvelope)?
        };
    }
    macro_rules! additional {
        () => {
            into_btree(d)
        };
    }
    let result = match kind {
        "position_opened" => {
            require_snapshot(snapshot, false)?;
            let v = PositionOpenedData {
                snapshot,
                position_ticket: ticket!("position_ticket"),
                order_ticket: ticket!("order_ticket"),
                side: side!(),
                volume: dec!("volume"),
                price_open: dec!("price_open"),
                additional: additional!(),
            };
            positive(v.volume)?;
            positive(v.price_open)?;
            WebSocketEventData::PositionOpened(v)
        }
        "position_updated" => {
            require_snapshot(snapshot, false)?;
            let v = PositionUpdatedData {
                snapshot,
                position_ticket: ticket!("position_ticket"),
                order_ticket: ticket!("order_ticket"),
                side: side!(),
                volume: optdec!("volume"),
                opened_volume: optdec!("opened_volume"),
                closed_volume: optdec!("closed_volume"),
                price_open: optdec!("price_open"),
                price_close: optdec!("price_close"),
                price_current: optdec!("price_current"),
                profit: optdec!("profit"),
                swap: optdec!("swap"),
                commission: optdec!("commission"),
                status: optional_string(&mut d, "status")?,
                action: optional_string(&mut d, "action")?,
                additional: additional!(),
            };
            if v.volume.is_none()
                && v.opened_volume.is_none()
                && v.closed_volume.is_none()
                && v.price_open.is_none()
                && v.price_close.is_none()
                && v.price_current.is_none()
                && v.profit.is_none()
                && v.swap.is_none()
                && v.commission.is_none()
                && v.status.is_none()
                && v.action.is_none()
            {
                return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
            }
            WebSocketEventData::PositionUpdated(v)
        }
        "position_closed" => {
            require_snapshot(snapshot, false)?;
            let v = PositionClosedData {
                snapshot,
                position_ticket: ticket!("position_ticket"),
                order_ticket: ticket!("order_ticket"),
                side: side!(),
                price_close: optdec!("price_close"),
                closed_volume: optdec!("closed_volume"),
                profit: optdec!("profit"),
                status: optional_string(&mut d, "status")?,
                action: optional_string(&mut d, "action")?,
                additional: additional!(),
            };
            if v.price_close.is_none()
                && v.closed_volume.is_none()
                && v.profit.is_none()
                && v.status.is_none()
                && v.action.is_none()
            {
                return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
            }
            WebSocketEventData::PositionClosed(v)
        }
        "position_partial_close" => {
            require_snapshot(snapshot, false)?;
            let v = PositionPartialCloseData {
                snapshot,
                position_ticket: ticket!("position_ticket"),
                order_ticket: ticket!("order_ticket"),
                side: side!(),
                closed_volume: dec!("closed_volume"),
                additional: additional!(),
            };
            positive(v.closed_volume)?;
            WebSocketEventData::PositionPartialClose(v)
        }
        "position_pnl_updated" => {
            require_snapshot(snapshot, false)?;
            let v = PositionPnlUpdatedData {
                snapshot,
                position_ticket: ticket!("position_ticket"),
                price_current: dec!("price_current"),
                profit: dec!("profit"),
                swap: optdec!("swap"),
                additional: additional!(),
            };
            positive(v.price_current)?;
            WebSocketEventData::PositionPnlUpdated(v)
        }
        "deal_created" => {
            require_snapshot(snapshot, false)?;
            let v = DealCreatedData {
                snapshot,
                deal_ticket: ticket!("deal_ticket"),
                order_ticket: ticket!("order_ticket"),
                entry: nonempty(&mut d, "entry")?,
                action: nonempty(&mut d, "action")?,
                side: side!(),
                volume: dec!("volume"),
                price: dec!("price"),
                deal_time: take_timestamp(&mut d, "deal_time")?,
                additional: additional!(),
            };
            positive(v.volume)?;
            positive(v.price)?;
            WebSocketEventData::DealCreated(v)
        }
        "account_updated" => {
            require_snapshot(snapshot, true)?;
            let target = take_i64(&mut d, "target_account_login")?;
            if target <= 0 {
                return Err(WebSocketProtocolErrorCode::ScopeMismatch);
            }
            WebSocketEventData::AccountUpdated(AccountUpdatedData {
                snapshot,
                target_account_login: target,
                balance: dec!("balance"),
                equity: dec!("equity"),
                margin: optdec!("margin"),
                free_margin: optdec!("free_margin"),
                margin_level: optdec!("margin_level"),
                credit: optdec!("credit"),
                additional: additional!(),
            })
        }
        "tick" => {
            require_snapshot(snapshot, false)?;
            let v = TickData {
                snapshot,
                bid: dec!("bid"),
                ask: dec!("ask"),
                source: nonempty(&mut d, "source")?,
                provider_time: take_timestamp(&mut d, "provider_time")?,
                additional: additional!(),
            };
            positive(v.bid)?;
            positive(v.ask)?;
            WebSocketEventData::Tick(v)
        }
        _ => return Err(WebSocketProtocolErrorCode::UnsupportedMessage),
    };
    Ok(result)
}

fn parse_error(
    mut o: Map<String, Value>,
    e: ProtocolExpectation<'_>,
) -> Result<WebSocketProtocolError, WebSocketProtocolErrorCode> {
    schema(&mut o)?;
    let code = WebSocketProtocolErrorCode::from(
        serde_json::from_value::<ServerWireErrorCode>(
            o.remove("code")
                .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)?,
        )
        .map_err(|_| WebSocketProtocolErrorCode::InvalidEnvelope)?,
    );
    let subscription_id = optional_string(&mut o, "subscription_id")?;
    if subscription_id
        .as_deref()
        .is_some_and(|id| !valid_server_id(id))
    {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    if let Some(subscription_id) = subscription_id.as_deref() {
        match_expected(subscription_id, e.subscription_id)?;
    }
    Ok(WebSocketProtocolError {
        code,
        retryable: take_bool(&mut o, "retryable")?,
        reconcile_required: take_bool(&mut o, "reconcile_required")?,
        subscription_id,
    })
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ServerWireErrorCode {
    InvalidFrame,
    MessageTooLarge,
    UnsupportedMessage,
    SessionExpired,
    SessionRevoked,
    OriginDenied,
    ScopeDenied,
    HeartbeatTimeout,
    ConsumerLag,
    ResumeUnavailable,
    DeliveryGap,
    UnsupportedSchema,
    UnsupportedProtocol,
    NatsUnavailable,
    ServerRestart,
    OutgoingEventTooLarge,
}

impl From<ServerWireErrorCode> for WebSocketProtocolErrorCode {
    fn from(value: ServerWireErrorCode) -> Self {
        match value {
            ServerWireErrorCode::InvalidFrame => Self::InvalidFrame,
            ServerWireErrorCode::MessageTooLarge => Self::MessageTooLarge,
            ServerWireErrorCode::UnsupportedMessage => Self::UnsupportedMessage,
            ServerWireErrorCode::SessionExpired => Self::SessionExpired,
            ServerWireErrorCode::SessionRevoked => Self::SessionRevoked,
            ServerWireErrorCode::OriginDenied => Self::OriginDenied,
            ServerWireErrorCode::ScopeDenied => Self::ScopeDenied,
            ServerWireErrorCode::HeartbeatTimeout => Self::HeartbeatTimeout,
            ServerWireErrorCode::ConsumerLag => Self::ConsumerLag,
            ServerWireErrorCode::ResumeUnavailable => Self::ResumeUnavailable,
            ServerWireErrorCode::DeliveryGap => Self::DeliveryGap,
            ServerWireErrorCode::UnsupportedSchema => Self::UnsupportedSchema,
            ServerWireErrorCode::UnsupportedProtocol => Self::UnsupportedProtocol,
            ServerWireErrorCode::NatsUnavailable => Self::NatsUnavailable,
            ServerWireErrorCode::ServerRestart => Self::ServerRestart,
            ServerWireErrorCode::OutgoingEventTooLarge => Self::OutgoingEventTooLarge,
        }
    }
}
fn parse_unsubscribed(
    mut o: Map<String, Value>,
    e: ProtocolExpectation<'_>,
) -> Result<ParsedServerMessage, WebSocketProtocolErrorCode> {
    schema(&mut o)?;
    let subscription_id = server_id(&mut o, "subscription_id")?;
    let connection_generation = server_id(&mut o, "connection_generation")?;
    match_expected(&subscription_id, e.subscription_id)?;
    match_expected(&connection_generation, e.connection_generation)?;
    Ok(ParsedServerMessage::Unsubscribed {
        subscription_id,
        connection_generation,
    })
}

#[derive(Debug, Default, Clone)]
pub(crate) struct DeliverySequenceTracker {
    generation: Option<String>,
    last: u64,
    invalid: bool,
}
impl DeliverySequenceTracker {
    pub(crate) fn reset(&mut self, generation: &str) {
        self.generation = Some(generation.into());
        self.last = 0;
        self.invalid = false;
    }
    pub(crate) fn observe(
        &mut self,
        generation: &str,
        sequence: u64,
    ) -> Result<(), WebSocketProtocolErrorCode> {
        if self.invalid
            || self.generation.as_deref() != Some(generation)
            || sequence == 0
            || sequence != self.last.saturating_add(1)
        {
            self.invalid = true;
            return Err(WebSocketProtocolErrorCode::SequenceViolation);
        }
        self.last = sequence;
        Ok(())
    }
}

fn schema(o: &mut Map<String, Value>) -> Result<(), WebSocketProtocolErrorCode> {
    if take_u64(o, "schema_version")? == 1 {
        Ok(())
    } else {
        Err(WebSocketProtocolErrorCode::UnsupportedSchema)
    }
}
fn take_string(o: &mut Map<String, Value>, k: &str) -> Result<String, WebSocketProtocolErrorCode> {
    o.remove(k)
        .and_then(|v| v.as_str().map(str::to_owned))
        .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)
}
fn optional_string(
    o: &mut Map<String, Value>,
    k: &str,
) -> Result<Option<String>, WebSocketProtocolErrorCode> {
    match o.remove(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(v)) => Ok(Some(v)),
        _ => Err(WebSocketProtocolErrorCode::InvalidEnvelope),
    }
}
fn take_bool(o: &mut Map<String, Value>, k: &str) -> Result<bool, WebSocketProtocolErrorCode> {
    o.remove(k)
        .and_then(|v| v.as_bool())
        .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)
}
fn take_u64(o: &mut Map<String, Value>, k: &str) -> Result<u64, WebSocketProtocolErrorCode> {
    o.remove(k)
        .and_then(|v| v.as_u64())
        .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)
}
fn take_i64(o: &mut Map<String, Value>, k: &str) -> Result<i64, WebSocketProtocolErrorCode> {
    o.remove(k)
        .and_then(|v| v.as_i64())
        .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)
}
fn optional_i64(
    o: &mut Map<String, Value>,
    k: &str,
) -> Result<Option<i64>, WebSocketProtocolErrorCode> {
    match o.remove(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope),
    }
}
fn take_object(
    o: &mut Map<String, Value>,
    k: &str,
) -> Result<Map<String, Value>, WebSocketProtocolErrorCode> {
    o.remove(k)
        .and_then(|v| v.as_object().cloned())
        .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)
}
fn nonempty(o: &mut Map<String, Value>, k: &str) -> Result<String, WebSocketProtocolErrorCode> {
    let v = take_string(o, k)?;
    if v.is_empty() {
        Err(WebSocketProtocolErrorCode::InvalidEnvelope)
    } else {
        Ok(v)
    }
}
fn server_id(o: &mut Map<String, Value>, k: &str) -> Result<String, WebSocketProtocolErrorCode> {
    let v = take_string(o, k)?;
    if valid_server_id(&v) {
        Ok(v)
    } else {
        Err(WebSocketProtocolErrorCode::InvalidEnvelope)
    }
}
fn take_decimal(
    o: &mut Map<String, Value>,
    k: &str,
) -> Result<DecimalValue, WebSocketProtocolErrorCode> {
    let v = take_string(o, k)?;
    canonical_decimal(&v)
}
fn optional_decimal(
    o: &mut Map<String, Value>,
    k: &str,
) -> Result<Option<DecimalValue>, WebSocketProtocolErrorCode> {
    match o.remove(k) {
        None => Ok(None),
        Some(Value::String(v)) => canonical_decimal(&v).map(Some),
        _ => Err(WebSocketProtocolErrorCode::InvalidEnvelope),
    }
}
fn canonical_decimal(v: &str) -> Result<DecimalValue, WebSocketProtocolErrorCode> {
    let bytes = v.as_bytes();
    if bytes.is_empty() || v == "-0" || v.starts_with('+') || v.contains(['e', 'E']) {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    let unsigned = v.strip_prefix('-').unwrap_or(v);
    let mut parts = unsigned.split('.');
    let whole = parts.next().unwrap();
    let frac = parts.next();
    if parts.next().is_some()
        || whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || (whole.len() > 1 && whole.starts_with('0'))
        || frac.is_some_and(|f| {
            f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) || f.ends_with('0')
        })
    {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    DecimalValue::from_str(v).map_err(|_| WebSocketProtocolErrorCode::InvalidEnvelope)
}
fn positive(v: DecimalValue) -> Result<(), WebSocketProtocolErrorCode> {
    if v.is_positive() {
        Ok(())
    } else {
        Err(WebSocketProtocolErrorCode::InvalidEnvelope)
    }
}
fn take_timestamp(
    o: &mut Map<String, Value>,
    k: &str,
) -> Result<String, WebSocketProtocolErrorCode> {
    let v = take_string(o, k)?;
    validate_timestamp(&v)?;
    Ok(v)
}
fn validate_timestamp(v: &str) -> Result<(), WebSocketProtocolErrorCode> {
    let bytes = v.as_bytes();
    if !v.ends_with('Z')
        || v.len() < 20
        || bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || bytes.get(10) != Some(&b'T')
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
        || !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
        || !bytes[11..13].iter().all(u8::is_ascii_digit)
        || !bytes[14..16].iter().all(u8::is_ascii_digit)
        || !bytes[17..19].iter().all(u8::is_ascii_digit)
        || (v.len() > 20 && bytes.get(19) != Some(&b'.'))
    {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    let dot = v.find('.');
    if let Some(dot) = dot {
        let digits = v.len() - dot - 2;
        if digits == 0
            || digits > 9
            || !v[dot + 1..v.len() - 1].bytes().all(|b| b.is_ascii_digit())
            || v.as_bytes()[v.len() - 2] == b'0'
        {
            return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
        }
    }
    let parsed =
        DateTime::parse_from_rfc3339(v).map_err(|_| WebSocketProtocolErrorCode::InvalidEnvelope)?;
    if parsed.offset().local_minus_utc() != 0 {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    Ok(())
}
fn parse_scopes(v: Value) -> Result<Vec<WebSocketScope>, WebSocketProtocolErrorCode> {
    let values = v
        .as_array()
        .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)?;
    if values.is_empty() {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    values
        .iter()
        .map(|v| {
            let mut o = v
                .as_object()
                .cloned()
                .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)?;
            match take_string(&mut o, "stream")?.as_str() {
                "positions" => scope_account(o, WebSocketAccountStream::Positions),
                "deals" => scope_account(o, WebSocketAccountStream::Deals),
                "account" => scope_account(o, WebSocketAccountStream::Account),
                "ticks" => {
                    let values = o
                        .remove("symbols")
                        .and_then(|v| v.as_array().cloned())
                        .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)?;
                    if !o.is_empty() {
                        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
                    }
                    WebSocketScope::ticks(
                        values
                            .into_iter()
                            .map(|v| {
                                v.as_str()
                                    .map(str::to_owned)
                                    .ok_or(WebSocketProtocolErrorCode::InvalidEnvelope)
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                    )
                }
                _ => Err(WebSocketProtocolErrorCode::InvalidEnvelope),
            }
        })
        .collect()
}
fn scope_account(
    mut o: Map<String, Value>,
    stream: WebSocketAccountStream,
) -> Result<WebSocketScope, WebSocketProtocolErrorCode> {
    let login = take_i64(&mut o, "account_login")?;
    if !o.is_empty() {
        return Err(WebSocketProtocolErrorCode::InvalidEnvelope);
    }
    WebSocketScope::account(stream, login)
}
fn validate_envelope_scope(
    kind: &str,
    scope: &WebSocketScope,
    login: Option<i64>,
    symbol: Option<&str>,
) -> Result<(), WebSocketProtocolErrorCode> {
    match scope {
        WebSocketScope::Account {
            stream: WebSocketAccountStream::Account,
            account_login,
        } if kind == "account_updated" && login == Some(*account_login) && symbol.is_none() => {
            Ok(())
        }
        WebSocketScope::Account {
            stream: WebSocketAccountStream::Positions | WebSocketAccountStream::Deals,
            account_login,
        } if login == Some(*account_login) && symbol.is_some_and(valid_symbol) => Ok(()),
        WebSocketScope::Ticks { symbols }
            if login.is_none() && symbol.is_some_and(|s| symbols.iter().any(|x| x == s)) =>
        {
            Ok(())
        }
        _ => Err(WebSocketProtocolErrorCode::ScopeMismatch),
    }
}
fn validate_event_kind_scope(
    kind: &str,
    scope: &WebSocketScope,
) -> Result<(), WebSocketProtocolErrorCode> {
    let valid = match scope {
        WebSocketScope::Account {
            stream: WebSocketAccountStream::Positions,
            ..
        } => matches!(
            kind,
            "position_opened"
                | "position_updated"
                | "position_closed"
                | "position_partial_close"
                | "position_pnl_updated"
        ),
        WebSocketScope::Account {
            stream: WebSocketAccountStream::Deals,
            ..
        } => kind == "deal_created",
        WebSocketScope::Account {
            stream: WebSocketAccountStream::Account,
            ..
        } => kind == "account_updated",
        WebSocketScope::Ticks { .. } => kind == "tick",
    };
    if valid {
        Ok(())
    } else {
        Err(WebSocketProtocolErrorCode::ScopeMismatch)
    }
}
fn require_snapshot(actual: bool, expected: bool) -> Result<(), WebSocketProtocolErrorCode> {
    if actual == expected {
        Ok(())
    } else {
        Err(WebSocketProtocolErrorCode::InvalidEnvelope)
    }
}
fn match_expected(actual: &str, expected: Option<&str>) -> Result<(), WebSocketProtocolErrorCode> {
    if expected.is_none_or(|v| v == actual) {
        Ok(())
    } else {
        Err(WebSocketProtocolErrorCode::ScopeMismatch)
    }
}
fn valid_symbol(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 32
        && v.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && v.bytes().all(|b| {
            b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}
fn valid_request_id(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}
fn valid_server_id(v: &str) -> bool {
    (16..=128).contains(&v.len())
        && v.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn valid_publisher_id(v: &str) -> bool {
    (16..=128).contains(&v.len())
        && v.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}
fn valid_broker(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 100
        && v.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && v.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}
fn into_btree(o: Map<String, Value>) -> BTreeMap<String, Value> {
    o.into_iter().collect()
}

impl fmt::Display for WebSocketProtocolErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SUB: &str = "subscription_id_123456";
    const GEN: &str = "generation_id_123456";
    fn expected<'a>(scope: &'a WebSocketScope) -> ProtocolExpectation<'a> {
        ProtocolExpectation {
            scope,
            subscription_id: Some(SUB),
            connection_generation: Some(GEN),
            broker_id: Some("achiever-financials"),
        }
    }
    fn event(kind: &str, data: Value) -> String {
        serde_json::json!({"schema_version":1,"subscription_id":SUB,"connection_generation":GEN,"delivery_sequence":1,"publisher_event_id":"publisher:event:1234","type":kind,"broker_id":"achiever-financials","account_login":42,"symbol":"EURUSD","event_time":"2026-08-26T12:15:44.123456789Z","data":data,"future":{"ok":true}}).to_string()
    }

    #[test]
    fn scope_normalizes_and_rejects_duplicates() {
        assert_eq!(
            WebSocketScope::ticks(["eurusd", "XAUUSD"]).unwrap(),
            WebSocketScope::Ticks {
                symbols: vec!["EURUSD".into(), "XAUUSD".into()]
            }
        );
        assert!(WebSocketScope::ticks(["eurusd", "EURUSD"]).is_err());
        assert!(WebSocketScope::account(WebSocketAccountStream::Account, 0).is_err())
    }
    #[test]
    fn controls_are_schema_aligned() {
        let s = WebSocketScope::account(WebSocketAccountStream::Positions, 42).unwrap();
        let value = serde_json::to_value(SubscribeControl::new(&s, None).unwrap()).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"type":"subscribe","stream":"positions","account_login":42,"delivery_mode":"reconcile"})
        );
        assert!(value.get("broker_id").is_none())
    }
    #[test]
    fn ack_enforces_reconcile_capabilities() {
        let scope = WebSocketScope::account(WebSocketAccountStream::Positions, 42).unwrap();
        let ack=serde_json::json!({"schema_version":1,"type":"subscription_ack","subscription_id":SUB,"connection_generation":GEN,"delivery_mode":"reconcile","replay_supported":false,"sequence_supported":false,"heartbeat":{"ping_interval_ms":30000,"read_timeout_ms":60000},"limits":{"incoming_message_bytes":65536,"outgoing_event_bytes":1048576,"outbound_queue_messages":256},"future":1}).to_string();
        assert!(matches!(
            parse_server_message(&ack, expected(&scope)),
            Ok(ParsedServerMessage::Ack(_))
        ));
        let drift = ack.replace("\"replay_supported\":false", "\"replay_supported\":true");
        assert_eq!(
            parse_server_message(&drift, expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::CapabilityMismatch
        )
    }
    #[test]
    fn exact_decimal_and_timestamp_are_strict() {
        for bad in ["1.0", "01", "-0", "1e2"] {
            assert!(canonical_decimal(bad).is_err(), "{bad}")
        }
        assert!(canonical_decimal("-1.25").is_ok());
        for bad in [
            "2026-08-26T12:15:44.1234567890Z",
            "2026-08-26T12:15:44+00:00",
            "2026-02-30T12:15:44Z",
            "2026-08-26T12:15:44z",
        ] {
            assert!(validate_timestamp(bad).is_err(), "{bad}")
        }
        assert!(validate_timestamp("2026-08-26T12:15:44.123456789Z").is_ok())
    }
    #[test]
    fn parses_position_and_preserves_additive_fields() {
        let scope = WebSocketScope::account(WebSocketAccountStream::Positions, 42).unwrap();
        let raw = event(
            "position_opened",
            serde_json::json!({"snapshot":false,"position_ticket":1,"order_ticket":2,"side":"buy","volume":"1.25","price_open":"1.10125","new_field":7}),
        );
        let ParsedServerMessage::Event(e) = parse_server_message(&raw, expected(&scope)).unwrap()
        else {
            panic!()
        };
        assert!(e.additional.contains_key("future"));
        let WebSocketEventData::PositionOpened(data) = &e.data else {
            panic!()
        };
        assert_eq!(data.additional["new_field"], 7)
    }

    #[test]
    fn parses_all_committed_delivery_fixtures_with_exact_scope_rules() {
        const FIXTURE_SUB: &str = "subscription_1234567890";
        const FIXTURE_GEN: &str = "generation_123456789012";
        let positions = WebSocketScope::account(WebSocketAccountStream::Positions, 200039).unwrap();
        let deals = WebSocketScope::account(WebSocketAccountStream::Deals, 200039).unwrap();
        let account = WebSocketScope::account(WebSocketAccountStream::Account, 200039).unwrap();
        let ticks = WebSocketScope::ticks(["XAUUSD"]).unwrap();
        let fixtures = [
            (
                include_str!("../contracts/websocket/v1/fixtures/delivery_position_opened.json"),
                &positions,
            ),
            (
                include_str!("../contracts/websocket/v1/fixtures/delivery_position_updated.json"),
                &positions,
            ),
            (
                include_str!("../contracts/websocket/v1/fixtures/delivery_position_closed.json"),
                &positions,
            ),
            (
                include_str!(
                    "../contracts/websocket/v1/fixtures/delivery_position_partial_close.json"
                ),
                &positions,
            ),
            (
                include_str!(
                    "../contracts/websocket/v1/fixtures/delivery_position_pnl_updated.json"
                ),
                &positions,
            ),
            (
                include_str!("../contracts/websocket/v1/fixtures/delivery_deal_created.json"),
                &deals,
            ),
            (
                include_str!("../contracts/websocket/v1/fixtures/delivery_account_updated.json"),
                &account,
            ),
            (
                include_str!("../contracts/websocket/v1/fixtures/delivery_tick.json"),
                &ticks,
            ),
        ];
        for (fixture, scope) in fixtures {
            let expectation = ProtocolExpectation {
                scope,
                subscription_id: Some(FIXTURE_SUB),
                connection_generation: Some(FIXTURE_GEN),
                broker_id: Some("achiever-financials"),
            };
            assert!(
                matches!(
                    parse_server_message(fixture, expectation),
                    Ok(ParsedServerMessage::Event(_))
                ),
                "fixture rejected: {fixture}"
            );
        }
    }

    #[test]
    fn account_symbol_null_is_required_without_weakening_symbol_scoped_events() {
        let account = WebSocketScope::account(WebSocketAccountStream::Account, 42).unwrap();
        let account_event = event(
            "account_updated",
            serde_json::json!({"snapshot":true,"target_account_login":42,"balance":"100","equity":"101.5"}),
        )
        .replace("\"symbol\":\"EURUSD\"", "\"symbol\":null");
        assert!(matches!(
            parse_server_message(&account_event, expected(&account)),
            Ok(ParsedServerMessage::Event(_))
        ));
        let wrong_account_symbol =
            account_event.replace("\"symbol\":null", "\"symbol\":\"EURUSD\"");
        assert_eq!(
            parse_server_message(&wrong_account_symbol, expected(&account)).unwrap_err(),
            WebSocketProtocolErrorCode::ScopeMismatch
        );

        let positions = WebSocketScope::account(WebSocketAccountStream::Positions, 42).unwrap();
        let position = event(
            "position_opened",
            serde_json::json!({"snapshot":false,"position_ticket":1,"order_ticket":2,"side":"buy","volume":"1","price_open":"1.1"}),
        )
        .replace("\"symbol\":\"EURUSD\"", "\"symbol\":null");
        assert_eq!(
            parse_server_message(&position, expected(&positions)).unwrap_err(),
            WebSocketProtocolErrorCode::ScopeMismatch
        );
    }
    #[test]
    fn parses_all_eight_schema_event_data_variants() {
        let cases = [
            (
                "position_opened",
                serde_json::json!({"snapshot":false,"position_ticket":1,"order_ticket":2,"side":"buy","volume":"1","price_open":"1.1"}),
            ),
            (
                "position_updated",
                serde_json::json!({"snapshot":false,"position_ticket":1,"order_ticket":2,"side":"sell","price_current":"1.2"}),
            ),
            (
                "position_closed",
                serde_json::json!({"snapshot":false,"position_ticket":1,"order_ticket":2,"side":"buy","profit":"-2.5"}),
            ),
            (
                "position_partial_close",
                serde_json::json!({"snapshot":false,"position_ticket":1,"order_ticket":2,"side":"buy","closed_volume":"0.5"}),
            ),
            (
                "position_pnl_updated",
                serde_json::json!({"snapshot":false,"position_ticket":1,"price_current":"1.2","profit":"3.5","swap":"-0.1"}),
            ),
            (
                "deal_created",
                serde_json::json!({"snapshot":false,"deal_ticket":3,"order_ticket":2,"entry":"out","action":"close","side":"sell","volume":"1","price":"1.2","deal_time":"2026-08-26T12:15:44Z"}),
            ),
            (
                "account_updated",
                serde_json::json!({"snapshot":true,"target_account_login":42,"balance":"100","equity":"101.5"}),
            ),
            (
                "tick",
                serde_json::json!({"snapshot":false,"bid":"1.1","ask":"1.2","source":"provider","provider_time":"2026-08-26T12:15:44.1Z"}),
            ),
        ];
        for (kind, data) in cases {
            let parsed = parse_data(kind, data.as_object().unwrap().clone())
                .unwrap_or_else(|error| panic!("{kind}: {error:?}"));
            assert!(matches!(
                (kind, parsed),
                ("position_opened", WebSocketEventData::PositionOpened(_))
                    | ("position_updated", WebSocketEventData::PositionUpdated(_))
                    | ("position_closed", WebSocketEventData::PositionClosed(_))
                    | (
                        "position_partial_close",
                        WebSocketEventData::PositionPartialClose(_)
                    )
                    | (
                        "position_pnl_updated",
                        WebSocketEventData::PositionPnlUpdated(_)
                    )
                    | ("deal_created", WebSocketEventData::DealCreated(_))
                    | ("account_updated", WebSocketEventData::AccountUpdated(_))
                    | ("tick", WebSocketEventData::Tick(_))
            ));
        }
    }
    #[test]
    fn rejects_numeric_decimal_scope_and_identity_drift() {
        let scope = WebSocketScope::account(WebSocketAccountStream::Positions, 42).unwrap();
        let numeric = event(
            "position_opened",
            serde_json::json!({"snapshot":false,"position_ticket":1,"order_ticket":2,"side":"buy","volume":1.25,"price_open":"1.1"}),
        );
        assert_eq!(
            parse_server_message(&numeric, expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::InvalidEnvelope
        );
        let wrong = numeric
            .replace("\"volume\":1.25", "\"volume\":\"1.25\"")
            .replace("\"account_login\":42", "\"account_login\":43");
        assert_eq!(
            parse_server_message(&wrong, expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::ScopeMismatch
        )
    }
    #[test]
    fn sequence_tracker_invalidates_generation_on_duplicate_or_gap() {
        let mut t = DeliverySequenceTracker::default();
        t.reset(GEN);
        assert!(t.observe(GEN, 1).is_ok());
        assert_eq!(
            t.observe(GEN, 3),
            Err(WebSocketProtocolErrorCode::SequenceViolation)
        );
        assert_eq!(
            t.observe(GEN, 2),
            Err(WebSocketProtocolErrorCode::SequenceViolation)
        );
        t.reset("new_generation_123");
        assert!(t.observe("new_generation_123", 1).is_ok())
    }
    #[test]
    fn close_codes_have_stable_retry_policy() {
        assert_eq!(WebSocketProtocolErrorCode::from_close_code(1000), None);
        assert_eq!(
            WebSocketProtocolErrorCode::from_close_code(4409),
            Some(WebSocketProtocolErrorCode::ConsumerLag)
        );
        assert!(WebSocketProtocolErrorCode::is_retryable_close_code(4503));
        assert!(!WebSocketProtocolErrorCode::is_retryable_close_code(4403));
        assert!(!WebSocketProtocolErrorCode::is_retryable_close_code(4412))
    }

    #[test]
    fn server_error_codes_and_subscription_identity_match_contract() {
        let scope = WebSocketScope::account(WebSocketAccountStream::Positions, 42).unwrap();
        let cases = [
            ("invalid_frame", WebSocketProtocolErrorCode::InvalidFrame),
            (
                "message_too_large",
                WebSocketProtocolErrorCode::MessageTooLarge,
            ),
            (
                "unsupported_message",
                WebSocketProtocolErrorCode::UnsupportedMessage,
            ),
            (
                "session_expired",
                WebSocketProtocolErrorCode::SessionExpired,
            ),
            (
                "session_revoked",
                WebSocketProtocolErrorCode::SessionRevoked,
            ),
            ("origin_denied", WebSocketProtocolErrorCode::OriginDenied),
            ("scope_denied", WebSocketProtocolErrorCode::ScopeDenied),
            (
                "heartbeat_timeout",
                WebSocketProtocolErrorCode::HeartbeatTimeout,
            ),
            ("consumer_lag", WebSocketProtocolErrorCode::ConsumerLag),
            (
                "resume_unavailable",
                WebSocketProtocolErrorCode::ResumeUnavailable,
            ),
            ("delivery_gap", WebSocketProtocolErrorCode::DeliveryGap),
            (
                "unsupported_schema",
                WebSocketProtocolErrorCode::UnsupportedSchema,
            ),
            (
                "unsupported_protocol",
                WebSocketProtocolErrorCode::UnsupportedProtocol,
            ),
            (
                "nats_unavailable",
                WebSocketProtocolErrorCode::NatsUnavailable,
            ),
            ("server_restart", WebSocketProtocolErrorCode::ServerRestart),
            (
                "outgoing_event_too_large",
                WebSocketProtocolErrorCode::OutgoingEventTooLarge,
            ),
        ];
        for (wire, expected_code) in cases {
            let raw = serde_json::json!({
                "schema_version": 1,
                "type": "error",
                "code": wire,
                "retryable": true,
                "reconcile_required": true,
                "subscription_id": SUB
            })
            .to_string();
            let ParsedServerMessage::Error(error) =
                parse_server_message(&raw, expected(&scope)).unwrap()
            else {
                panic!("{wire} did not parse as an error")
            };
            assert_eq!(error.code, expected_code, "{wire}");
        }

        let sdk_local = serde_json::json!({"schema_version":1,"type":"error","code":"invalid_envelope","retryable":false,"reconcile_required":true}).to_string();
        assert_eq!(
            parse_server_message(&sdk_local, expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::InvalidEnvelope
        );
        let cross_subscription = serde_json::json!({"schema_version":1,"type":"error","code":"consumer_lag","retryable":true,"reconcile_required":true,"subscription_id":"other_subscription_12345"}).to_string();
        assert_eq!(
            parse_server_message(&cross_subscription, expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::ScopeMismatch
        );
    }

    #[test]
    fn parser_preserves_stable_failure_codes() {
        let scope = WebSocketScope::account(WebSocketAccountStream::Positions, 42).unwrap();
        assert_eq!(
            parse_server_message("not-json", expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::InvalidFrame
        );
        let unknown = serde_json::json!({"type":"future_event"}).to_string();
        assert_eq!(
            parse_server_message(&unknown, expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::UnsupportedMessage
        );
        let unsupported_schema = serde_json::json!({"type":"error","schema_version":2,"code":"consumer_lag","retryable":true,"reconcile_required":true}).to_string();
        assert_eq!(
            parse_server_message(&unsupported_schema, expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::UnsupportedSchema
        );
        let oversized = "x".repeat(WS_OUTGOING_EVENT_BYTES as usize + 1);
        assert_eq!(
            parse_server_message(&oversized, expected(&scope)).unwrap_err(),
            WebSocketProtocolErrorCode::MessageTooLarge
        );
    }
}
