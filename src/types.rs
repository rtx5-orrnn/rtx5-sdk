use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::ops::Deref;
use std::str::FromStr;
use zeroize::Zeroize;

/// Server-reported disposition of a secure idempotent finance mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdempotencyStatus {
    New,
    Replayed,
}

/// Body and idempotency disposition returned by a secure finance mutation.
#[derive(Debug, Clone, PartialEq)]
pub struct IdempotentResponse {
    pub body: Value,
    pub idempotency_status: Option<IdempotencyStatus>,
}

impl Deref for IdempotentResponse {
    type Target = Value;

    fn deref(&self) -> &Self::Target {
        &self.body
    }
}

impl fmt::Display for IdempotentResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.body.fmt(f)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ManagerLoginRequest {
    pub user: String,
    pub password: String,
    pub server: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broker_id: Option<String>,
}

impl fmt::Debug for ManagerLoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManagerLoginRequest")
            .field("user", &self.user)
            .field("password", &"<redacted>")
            .field("server", &self.server)
            .field("broker_id", &self.broker_id)
            .finish()
    }
}

impl Zeroize for ManagerLoginRequest {
    fn zeroize(&mut self) {
        self.password.zeroize();
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct CreateAccountRequest {
    pub master_password: String,
    pub group: String,
    #[serde(default)]
    pub investor_password: Option<String>,
    #[serde(default)]
    pub leverage: Option<u32>,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub zip_code: Option<String>,
    #[serde(default)]
    pub company: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub credit: Option<f64>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub account_mode: Option<AccountMode>,
    #[serde(default)]
    pub margin_call_level: Option<f64>,
    #[serde(default)]
    pub stop_out_level: Option<f64>,
    #[serde(default)]
    pub commission_rate: Option<f64>,
    #[serde(default)]
    pub swap_free: Option<bool>,
    #[serde(default)]
    pub negative_balance_protection: Option<bool>,
    #[serde(default)]
    pub mqid: Option<String>,
}

impl fmt::Debug for CreateAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateAccountRequest")
            .field("master_password", &"<redacted>")
            .field(
                "investor_password",
                &self.investor_password.as_ref().map(|_| "<redacted>"),
            )
            .field("group", &self.group)
            .finish_non_exhaustive()
    }
}

impl Zeroize for CreateAccountRequest {
    fn zeroize(&mut self) {
        self.master_password.zeroize();
        if let Some(password) = &mut self.investor_password {
            password.zeroize();
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountMode {
    Hedging,
    Netting,
}

impl AccountMode {
    pub(crate) fn as_query_value(self) -> &'static str {
        match self {
            Self::Hedging => "hedging",
            Self::Netting => "netting",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CreateAccountAndDepositRequest {
    pub account: CreateAccountRequest,
    pub amount: f64,
}

impl fmt::Debug for CreateAccountAndDepositRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateAccountAndDepositRequest")
            .field("account", &self.account)
            .field("amount", &self.amount)
            .finish()
    }
}

impl Zeroize for CreateAccountAndDepositRequest {
    fn zeroize(&mut self) {
        self.account.zeroize();
    }
}

/// An exact base-10 value for money, prices, percentages, rates, and lot sizes.
///
/// This type serializes as a JSON string for general serde use. Secure finance
/// methods validate its exact decimal text before emitting a JSON number because
/// that backend contract requires numeric request fields. Construction from
/// floating-point values is intentionally not provided: parse a decimal string
/// or construct a [`rust_decimal::Decimal`] directly so the value never passes
/// through `f64` inside the SDK.
///
/// Deserialization also accepts JSON number tokens and parses their lexical
/// representation directly. This preserves the bytes delivered by the server,
/// but cannot recover precision already lost when an upstream Go `float64` was
/// encoded.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecimalValue(rust_decimal::Decimal);

impl DecimalValue {
    pub fn new(value: rust_decimal::Decimal) -> Self {
        Self(value)
    }

    pub fn as_decimal(&self) -> &rust_decimal::Decimal {
        &self.0
    }

    pub(crate) fn is_positive(self) -> bool {
        self.0 > rust_decimal::Decimal::ZERO
    }
}

impl From<rust_decimal::Decimal> for DecimalValue {
    fn from(value: rust_decimal::Decimal) -> Self {
        Self::new(value)
    }
}

impl FromStr for DecimalValue {
    type Err = crate::error::Rtx5Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        rust_decimal::Decimal::from_str(value)
            .map(Self)
            .map_err(|_| crate::error::Rtx5Error::InvalidInput(format!("invalid decimal: {value}")))
    }
}

impl TryFrom<&str> for DecimalValue {
    type Error = crate::error::Rtx5Error;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl fmt::Display for DecimalValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for DecimalValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DecimalValue")
            .field(&self.to_string())
            .finish()
    }
}

impl Serialize for DecimalValue {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for DecimalValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum WireDecimal {
            String(String),
            Number(serde_json::Number),
        }

        let value = match WireDecimal::deserialize(deserializer)? {
            WireDecimal::String(value) => value,
            WireDecimal::Number(value) => value.to_string(),
        };
        value.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct CreateAccountExactRequest {
    pub master_password: String,
    pub group: String,
    #[serde(default)]
    pub investor_password: Option<String>,
    #[serde(default)]
    pub leverage: Option<u32>,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub zip_code: Option<String>,
    #[serde(default)]
    pub company: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub credit: Option<DecimalValue>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub account_mode: Option<AccountMode>,
    #[serde(default)]
    pub margin_call_level: Option<DecimalValue>,
    #[serde(default)]
    pub stop_out_level: Option<DecimalValue>,
    #[serde(default)]
    pub commission_rate: Option<DecimalValue>,
    #[serde(default)]
    pub swap_free: Option<bool>,
    #[serde(default)]
    pub negative_balance_protection: Option<bool>,
    #[serde(default)]
    pub mqid: Option<String>,
}

impl fmt::Debug for CreateAccountExactRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateAccountExactRequest")
            .field("master_password", &"<redacted>")
            .field(
                "investor_password",
                &self.investor_password.as_ref().map(|_| "<redacted>"),
            )
            .field("group", &self.group)
            .finish_non_exhaustive()
    }
}

impl Zeroize for CreateAccountExactRequest {
    fn zeroize(&mut self) {
        self.master_password.zeroize();
        if let Some(password) = &mut self.investor_password {
            password.zeroize();
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CreateAccountAndDepositExactRequest {
    pub account: CreateAccountExactRequest,
    pub amount: DecimalValue,
}

impl fmt::Debug for CreateAccountAndDepositExactRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateAccountAndDepositExactRequest")
            .field("account", &self.account)
            .field("amount", &self.amount)
            .finish()
    }
}

impl Zeroize for CreateAccountAndDepositExactRequest {
    fn zeroize(&mut self) {
        self.account.zeroize();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderSendExactRequest {
    pub login: i64,
    pub symbol: String,
    pub operation: String,
    pub lots: DecimalValue,
    #[serde(default)]
    pub price: Option<DecimalValue>,
    #[serde(default)]
    pub stop_loss: Option<DecimalValue>,
    #[serde(default)]
    pub take_profit: Option<DecimalValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderCloseExactRequest {
    pub login: i64,
    pub ticket: i64,
    #[serde(default)]
    pub lots: Option<DecimalValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderModifyExactRequest {
    pub login: i64,
    pub ticket: i64,
    #[serde(default)]
    pub price: Option<DecimalValue>,
    #[serde(default)]
    pub stop_loss: Option<DecimalValue>,
    #[serde(default)]
    pub take_profit: Option<DecimalValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BalanceAdjustmentExactRequest {
    pub login: i64,
    pub amount: DecimalValue,
    pub action: BalanceAction,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderSendRequest {
    pub login: i64,
    pub symbol: String,
    pub operation: String,
    pub lots: f64,
    #[serde(default)]
    pub price: Option<f64>,
    #[serde(default)]
    pub stop_loss: Option<f64>,
    #[serde(default)]
    pub take_profit: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderCloseRequest {
    pub login: i64,
    pub ticket: i64,
    #[serde(default)]
    pub lots: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrderModifyRequest {
    pub login: i64,
    pub ticket: i64,
    #[serde(default)]
    pub price: Option<f64>,
    #[serde(default)]
    pub stop_loss: Option<f64>,
    #[serde(default)]
    pub take_profit: Option<f64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BalanceAction {
    Deposit,
    Withdraw,
    Credit,
    Correction,
    Bonus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BalanceAdjustmentRequest {
    pub login: i64,
    pub amount: f64,
    pub action: BalanceAction,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeRangeRequest {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginTimeRangeRequest {
    pub login: i64,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupTimeRangeRequest {
    pub group: String,
    pub from: String,
    pub to: String,
}

/// A secret UTF-8 value whose `Debug` output is always redacted and whose
/// allocation is zeroized when dropped.
#[derive(Clone)]
pub struct SecretString(zeroize::Zeroizing<String>);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(zeroize::Zeroizing::new(value.into()))
    }

    pub(crate) fn expose_secret(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl Serialize for SecretString {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.expose_secret())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordKind {
    Master,
    Investor,
}

impl PasswordKind {
    pub(crate) const fn as_wire_value(self) -> &'static str {
        match self {
            Self::Master => "USER_PASS_MAIN",
            Self::Investor => "USER_PASS_INVESTOR",
        }
    }
}

#[derive(Clone)]
pub struct PasswordChangeRequest {
    pub login: i64,
    pub password: SecretString,
    pub kind: PasswordKind,
}

impl fmt::Debug for PasswordChangeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordChangeRequest")
            .field("login", &self.login)
            .field("password", &"<redacted>")
            .field("kind", &self.kind)
            .finish()
    }
}

#[derive(Debug, Clone, Default)]
pub struct AccountRestrictionSetRequest {
    pub login: i64,
    pub no_trading: bool,
    pub no_deposit: bool,
    pub no_withdraw: bool,
    pub close_only: bool,
    pub max_lot: Option<DecimalValue>,
    pub max_total_lot: Option<DecimalValue>,
    pub spread_markup: Option<DecimalValue>,
    pub custom_leverage: Option<u32>,
    pub a_book_override: bool,
    pub b_book_override: bool,
    pub execution_delay_ms: Option<u32>,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pagination {
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct DealRequestByLoginsRequest {
    pub logins: Vec<i64>,
    pub from: String,
    pub to: String,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct AccountDetails {
    pub login: i64,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Group")]
    pub group: String,
    #[serde(rename = "Leverage")]
    pub leverage: i64,
    #[serde(rename = "Currency")]
    pub currency: String,
    pub balance: DecimalValue,
    #[serde(rename = "Credit")]
    pub credit: DecimalValue,
    pub equity: DecimalValue,
    pub margin: DecimalValue,
    #[serde(rename = "marginFree")]
    pub margin_free: DecimalValue,
    #[serde(rename = "marginLevel")]
    pub margin_level: DecimalValue,
    pub profit: DecimalValue,
    pub storage: DecimalValue,
    pub floating: DecimalValue,
    #[serde(rename = "marginLeverage")]
    pub margin_leverage: i64,
    #[serde(rename = "Status")]
    pub status: String,
    #[serde(rename = "FirstName")]
    pub first_name: String,
    #[serde(rename = "LastName")]
    pub last_name: String,
    #[serde(rename = "Email")]
    pub email: String,
    #[serde(rename = "Phone")]
    pub phone: String,
    #[serde(rename = "Country")]
    pub country: String,
    #[serde(rename = "City")]
    pub city: String,
    #[serde(rename = "Address")]
    pub address: String,
    #[serde(rename = "ZipCode")]
    pub zip_code: String,
    #[serde(rename = "Company")]
    pub company: String,
    #[serde(rename = "Comment")]
    pub comment: String,
    #[serde(rename = "Registration")]
    pub registration: Option<i64>,
    #[serde(rename = "LastAccess")]
    pub last_access: Option<i64>,
    #[serde(rename = "LastIP")]
    pub last_ip: String,
    #[serde(rename = "MQID")]
    pub mqid: String,
    #[serde(rename = "AccountMode")]
    pub account_mode: String,
    #[serde(rename = "marginMode")]
    pub margin_mode: i64,
    #[serde(rename = "MarginCallLevel")]
    pub margin_call_level: DecimalValue,
    #[serde(rename = "StopOutLevel")]
    pub stop_out_level: DecimalValue,
    #[serde(rename = "CommissionRate")]
    pub commission_rate: DecimalValue,
    #[serde(rename = "SwapFree")]
    pub swap_free: bool,
    #[serde(rename = "NegativeBalanceProtection")]
    pub negative_balance_protection: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Position {
    #[serde(rename = "positionTicket")]
    pub position_ticket: i64,
    pub login: i64,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default, rename = "accountName")]
    pub account_name: Option<String>,
    #[serde(default, rename = "accountGroup")]
    pub account_group: Option<String>,
    pub symbol: String,
    pub action: String,
    #[serde(rename = "volumeExt")]
    pub volume_ext: i64,
    pub lots: DecimalValue,
    #[serde(rename = "priceOpen")]
    pub price_open: DecimalValue,
    #[serde(rename = "priceCurrent")]
    pub price_current: DecimalValue,
    #[serde(rename = "priceSl")]
    pub price_sl: DecimalValue,
    #[serde(rename = "priceTp")]
    pub price_tp: DecimalValue,
    pub storage: DecimalValue,
    pub profit: DecimalValue,
    #[serde(rename = "timeCreate")]
    pub time_create: i64,
    #[serde(rename = "timeUpdate")]
    pub time_update: i64,
    pub comment: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Order {
    pub ticket: i64,
    pub login: i64,
    pub symbol: String,
    pub side: String,
    pub volume: i64,
    pub lots: DecimalValue,
    #[serde(rename = "openPrice")]
    pub open_price: DecimalValue,
    #[serde(rename = "closePrice")]
    pub close_price: DecimalValue,
    #[serde(rename = "openTime")]
    pub open_time: i64,
    #[serde(rename = "closeTime")]
    pub close_time: i64,
    pub profit: DecimalValue,
    pub swap: DecimalValue,
    pub commission: DecimalValue,
    pub state: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Deal {
    pub deal: i64,
    pub order: i64,
    pub login: i64,
    pub symbol: String,
    pub action: String,
    pub entry: String,
    #[serde(rename = "volumeExt")]
    pub volume_ext: i64,
    pub lots: DecimalValue,
    pub price: DecimalValue,
    pub profit: DecimalValue,
    pub storage: DecimalValue,
    pub commission: DecimalValue,
    pub fee: DecimalValue,
    pub time: i64,
    pub comment: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Tick {
    pub symbol: String,
    pub bid: DecimalValue,
    pub ask: DecimalValue,
    pub time: i64,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Candle {
    pub time: i64,
    pub open: DecimalValue,
    pub high: DecimalValue,
    pub low: DecimalValue,
    pub close: DecimalValue,
    pub volume: i64,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct DailyReport {
    pub login: i64,
    pub group: String,
    pub date: String,
    #[serde(rename = "dateTime")]
    pub date_time: i64,
    pub balance: DecimalValue,
    pub equity: DecimalValue,
    pub profit: DecimalValue,
    #[serde(rename = "profitEquity")]
    pub profit_equity: DecimalValue,
    pub deposit: DecimalValue,
    pub withdrawal: DecimalValue,
    pub credit: DecimalValue,
    pub additional: DecimalValue,
    #[serde(rename = "interestRate")]
    pub interest_rate: DecimalValue,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct AccountRestriction {
    #[serde(rename = "accountLogin")]
    pub account_login: i64,
    #[serde(rename = "noTrading")]
    pub no_trading: bool,
    #[serde(rename = "noDeposit")]
    pub no_deposit: bool,
    #[serde(rename = "noWithdraw")]
    pub no_withdraw: bool,
    #[serde(rename = "closeOnly")]
    pub close_only: bool,
    #[serde(rename = "maxLot")]
    pub max_lot: DecimalValue,
    #[serde(rename = "maxTotalLot")]
    pub max_total_lot: DecimalValue,
    #[serde(rename = "customSpreadMarkup")]
    pub custom_spread_markup: DecimalValue,
    #[serde(rename = "customLeverage")]
    pub custom_leverage: i64,
    #[serde(rename = "aBookOverride")]
    pub a_book_override: bool,
    #[serde(rename = "bBookOverride")]
    pub b_book_override: bool,
    #[serde(rename = "executionDelayMs")]
    pub execution_delay_ms: i64,
    #[serde(rename = "spreadOverrides")]
    pub spread_overrides: Value,
    #[serde(rename = "setBy")]
    pub set_by: i64,
    #[serde(rename = "setAt")]
    pub set_at: i64,
    pub notes: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct MutationResult {
    pub login: i64,
    #[serde(default)]
    pub updated: Option<bool>,
    #[serde(default)]
    pub cleared: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordChangeResult;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct PermissionInfo {
    pub key: String,
    pub label: String,
    pub description: String,
    pub category: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ApiErrorBody {
    pub message: String,
    pub code: String,
    #[serde(default, rename = "stackTrace")]
    pub stack_trace: Option<Value>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RawResponse {
    pub value: Value,
}

impl fmt::Debug for RawResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RawResponse")
            .field("value", &"<redacted>")
            .finish()
    }
}

/// Validated trading-group configuration.
///
/// Replaces passing an arbitrary `serde_json::Value` straight to
/// `/GroupCreate` / `/GroupUpdate`: the bounded fields are range-checked by
/// [`GroupConfig::validate`] before the request is sent, so a typo'd leverage or
/// a negative spread can never reach the backend. Backend-specific extras that
/// the SDK does not model can still be supplied via [`GroupConfig::extra`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupConfig {
    /// Group name/path, e.g. `demo/STD`.
    pub name: String,
    /// Display currency for the group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// Default leverage (1..=10000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leverage: Option<u32>,
    /// Spread in points (>= 0, finite).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread: Option<f64>,
    /// Contract size (> 0, finite).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_size: Option<f64>,
    /// Margin-call level percentage (>= 0, finite).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_call_level: Option<f64>,
    /// Stop-out level percentage (>= 0, finite).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_out_level: Option<f64>,
    /// Free-form backend-specific fields not modelled above. Merged into the
    /// request body verbatim.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, Value>,
}

/// Upper bound for group leverage; rejects obviously bogus values.
pub const MAX_GROUP_LEVERAGE: u32 = 10_000;

impl GroupConfig {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    /// Range-check the bounded fields. Returns the offending field message on
    /// failure (mapped to `Rtx5Error::InvalidInput` by the caller).
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("group name is required".into());
        }
        if let Some(lev) = self.leverage
            && (lev == 0 || lev > MAX_GROUP_LEVERAGE)
        {
            return Err(format!(
                "leverage must be between 1 and {MAX_GROUP_LEVERAGE}, got {lev}"
            ));
        }
        check_finite_min("spread", self.spread, 0.0)?;
        check_positive("contract_size", self.contract_size)?;
        check_finite_min("margin_call_level", self.margin_call_level, 0.0)?;
        check_finite_min("stop_out_level", self.stop_out_level, 0.0)?;
        if let (Some(mc), Some(so)) = (self.margin_call_level, self.stop_out_level)
            && so > mc
        {
            return Err(format!(
                "stop_out_level ({so}) must not exceed margin_call_level ({mc})"
            ));
        }
        Ok(())
    }

    /// Serialize into the request body after validation succeeds. Modelled fields
    /// win over any same-named key in `extra`.
    pub(crate) fn to_body(&self) -> serde_json::Map<String, Value> {
        let mut map = self.extra.clone();
        map.insert("name".into(), Value::String(self.name.clone()));
        if let Some(currency) = &self.currency {
            map.insert("currency".into(), Value::String(currency.clone()));
        }
        if let Some(leverage) = self.leverage {
            map.insert("leverage".into(), Value::from(leverage));
        }
        insert_opt_f64(&mut map, "spread", self.spread);
        insert_opt_f64(&mut map, "contract_size", self.contract_size);
        insert_opt_f64(&mut map, "margin_call_level", self.margin_call_level);
        insert_opt_f64(&mut map, "stop_out_level", self.stop_out_level);
        map
    }
}

fn check_finite_min(field: &str, value: Option<f64>, min: f64) -> std::result::Result<(), String> {
    if let Some(v) = value {
        if !v.is_finite() {
            return Err(format!("{field} must be finite, got {v}"));
        }
        if v < min {
            return Err(format!("{field} must be >= {min}, got {v}"));
        }
    }
    Ok(())
}

fn check_positive(field: &str, value: Option<f64>) -> std::result::Result<(), String> {
    if let Some(v) = value
        && (!v.is_finite() || v <= 0.0)
    {
        return Err(format!("{field} must be a finite value > 0, got {v}"));
    }
    Ok(())
}

fn insert_opt_f64(map: &mut serde_json::Map<String, Value>, key: &str, value: Option<f64>) {
    if let Some(v) = value
        && let Some(num) = serde_json::Number::from_f64(v)
    {
        map.insert(key.to_string(), Value::Number(num));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_value_preserves_exact_strings_and_serde_uses_strings() {
        let noisy: DecimalValue = "0.30000000000000004".parse().unwrap();
        let long: DecimalValue = "1.234567890123".try_into().unwrap();
        assert_eq!(noisy.to_string(), "0.30000000000000004");
        assert_eq!(long.to_string(), "1.234567890123");
        assert_eq!(
            serde_json::to_string(&noisy).unwrap(),
            "\"0.30000000000000004\""
        );
        assert_eq!(
            serde_json::from_str::<DecimalValue>("\"1.234567890123\"").unwrap(),
            long
        );
        assert!("not-a-decimal".parse::<DecimalValue>().is_err());
        assert!(
            "999999999999999999999999999999999999999"
                .parse::<DecimalValue>()
                .is_err()
        );
    }

    #[test]
    fn decimal_value_accepts_number_tokens_without_deserializing_through_f64() {
        let number = serde_json::from_str::<DecimalValue>("1.234567890123456789").unwrap();
        let string = serde_json::from_str::<DecimalValue>(r#""1.234567890123456789""#).unwrap();
        assert_eq!(number, string);
        assert_eq!(number.to_string(), "1.234567890123456789");
    }

    #[test]
    fn typed_models_honor_wire_casing_nulls_and_unknown_fields() {
        let account: AccountDetails = serde_json::from_value(serde_json::json!({
            "login": 42, "Name": "Ada", "Group": "demo/STD", "Leverage": 100,
            "Currency": "USD", "balance": 10.25, "Credit": "0", "equity": 11,
            "margin": 1, "marginFree": 10, "marginLevel": 1100, "profit": 0.75,
            "storage": 0, "floating": 0.75, "marginLeverage": 100, "Status": "enabled",
            "FirstName": "Ada", "LastName": "Lovelace", "Email": "a@example.test",
            "Phone": "", "Country": "GB", "City": "London", "Address": "",
            "ZipCode": "", "Company": "", "Comment": "", "Registration": null,
            "LastAccess": null, "LastIP": "", "MQID": "", "AccountMode": "hedging",
            "marginMode": 0, "MarginCallLevel": 50, "StopOutLevel": "30.5",
            "CommissionRate": 0, "SwapFree": false, "NegativeBalanceProtection": true,
            "futureField": {"ignored": true}
        }))
        .unwrap();
        assert_eq!(account.name, "Ada");
        assert_eq!(account.registration, None);
        assert_eq!(account.last_access, None);
        assert_eq!(account.balance.to_string(), "10.25");

        let position: Position = serde_json::from_value(serde_json::json!({
            "positionTicket": 1, "login": 42, "username": "ada", "accountName": "Ada",
            "accountGroup": "demo/STD", "symbol": "EURUSD", "action": "BUY",
            "volumeExt": 10000, "lots": 0.1, "priceOpen": 1.2, "priceCurrent": 1.3,
            "priceSl": 0, "priceTp": 0, "storage": 0, "profit": 10,
            "timeCreate": 1, "timeUpdate": 2, "comment": "", "unknown": true
        }))
        .unwrap();
        assert_eq!(position.account_group.as_deref(), Some("demo/STD"));

        let position_without_manager_identity: Position =
            serde_json::from_value(serde_json::json!({
                "positionTicket": 1, "login": 42, "symbol": "EURUSD", "action": "BUY",
                "volumeExt": 10000, "lots": "0.1", "priceOpen": "1.2", "priceCurrent": "1.3",
                "priceSl": "0", "priceTp": "0", "storage": "0", "profit": "10",
                "timeCreate": 1, "timeUpdate": 2, "comment": ""
            }))
            .unwrap();
        assert_eq!(position_without_manager_identity.username, None);
    }

    #[test]
    fn order_fixture_matches_opened_orders_contract_and_rejects_bad_shapes() {
        let order: Order = serde_json::from_value(serde_json::json!({
            "ticket": 991, "login": 42, "symbol": "EURUSD", "side": "BUY",
            "volume": 10000, "lots": 0.1, "openPrice": "1.10125",
            "closePrice": 1.1025, "openTime": 1770000000, "closeTime": 0,
            "profit": 12.5, "swap": -0.25, "commission": -0.75,
            "state": "PLACED", "futureField": null
        }))
        .unwrap();
        assert_eq!(order.ticket, 991);
        assert_eq!(order.open_price.to_string(), "1.10125");
        assert_eq!(order.close_time, 0);

        let missing_required = serde_json::json!({
            "ticket": 991, "login": 42, "symbol": "EURUSD", "side": "BUY",
            "volume": 10000, "lots": 0.1, "openPrice": 1.1,
            "closePrice": 1.2, "openTime": 1, "closeTime": 0,
            "profit": 0, "swap": 0, "commission": 0
        });
        assert!(serde_json::from_value::<Order>(missing_required).is_err());
        let null_required = serde_json::json!({
            "ticket": 991, "login": 42, "symbol": "EURUSD", "side": "BUY",
            "volume": 10000, "lots": null, "openPrice": 1.1,
            "closePrice": 1.2, "openTime": 1, "closeTime": 0,
            "profit": 0, "swap": 0, "commission": 0, "state": "PLACED"
        });
        assert!(serde_json::from_value::<Order>(null_required).is_err());
    }

    #[test]
    fn deal_fixture_matches_deal_request_contract_and_rejects_bad_shapes() {
        let deal: Deal = serde_json::from_value(serde_json::json!({
            "deal": 501, "order": 991, "login": 42, "symbol": "EURUSD",
            "action": "BUY", "entry": "OUT", "volumeExt": 10000,
            "lots": "0.1", "price": 1.1025, "profit": 12.5,
            "storage": -0.25, "commission": -0.75, "fee": 0,
            "time": 1770000300, "comment": "closed", "unknown": {"ignored": true}
        }))
        .unwrap();
        assert_eq!(deal.deal, 501);
        assert_eq!(deal.volume_ext, 10000);
        assert_eq!(deal.fee.to_string(), "0");

        let wrong_casing = serde_json::json!({
            "deal": 501, "order": 991, "login": 42, "symbol": "EURUSD",
            "action": "BUY", "entry": "OUT", "volume_ext": 10000,
            "lots": 0.1, "price": 1.1, "profit": 1, "storage": 0,
            "commission": 0, "fee": 0, "time": 1, "comment": ""
        });
        assert!(serde_json::from_value::<Deal>(wrong_casing).is_err());
        let null_required = serde_json::json!({
            "deal": 501, "order": 991, "login": 42, "symbol": null,
            "action": "BUY", "entry": "OUT", "volumeExt": 10000,
            "lots": 0.1, "price": 1.1, "profit": 1, "storage": 0,
            "commission": 0, "fee": 0, "time": 1, "comment": ""
        });
        assert!(serde_json::from_value::<Deal>(null_required).is_err());
    }

    #[test]
    fn market_fixtures_match_tick_and_candle_contracts() {
        let tick: Tick = serde_json::from_value(serde_json::json!({
            "symbol": "XAUUSD", "bid": "2412.125", "ask": 2412.375,
            "time": 1770000400, "unknown": null
        }))
        .unwrap();
        assert_eq!(tick.bid.to_string(), "2412.125");

        let candle: Candle = serde_json::from_value(serde_json::json!({
            "time": 1770000000, "open": 1.1, "high": "1.2", "low": 1.05,
            "close": 1.15, "volume": 12345, "futureField": true
        }))
        .unwrap();
        assert_eq!(candle.high.to_string(), "1.2");
        assert_eq!(candle.volume, 12345);

        assert!(
            serde_json::from_value::<Tick>(serde_json::json!({
                "symbol": "XAUUSD", "bid": null, "ask": 2412.375, "time": 1
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<Candle>(serde_json::json!({
                "time": 1, "open": 1.1, "high": 1.2, "low": 1.0,
                "close": "not-a-decimal", "volume": 10
            }))
            .is_err()
        );
    }

    #[test]
    fn daily_report_fixture_matches_contract_and_rejects_missing_or_null_fields() {
        let report: DailyReport = serde_json::from_value(serde_json::json!({
            "login": 42, "group": "demo/STD", "date": "2026-02-02",
            "dateTime": 1770000000, "balance": "1000.25", "equity": 1012.5,
            "profit": 12.25, "profitEquity": "12.5", "deposit": 1000,
            "withdrawal": 0, "credit": 0, "additional": 0,
            "interestRate": "0.015", "unknown": [1, 2, 3]
        }))
        .unwrap();
        assert_eq!(report.date_time, 1770000000);
        assert_eq!(report.profit_equity.to_string(), "12.5");
        assert_eq!(report.interest_rate.to_string(), "0.015");

        let missing_required = serde_json::json!({
            "login": 42, "group": "demo/STD", "date": "2026-02-02",
            "dateTime": 1770000000, "balance": 1000, "equity": 1000,
            "profit": 0, "profitEquity": 0, "deposit": 1000,
            "withdrawal": 0, "credit": 0, "additional": 0
        });
        assert!(serde_json::from_value::<DailyReport>(missing_required).is_err());
        let null_required = serde_json::json!({
            "login": 42, "group": null, "date": "2026-02-02",
            "dateTime": 1770000000, "balance": 1000, "equity": 1000,
            "profit": 0, "profitEquity": 0, "deposit": 1000,
            "withdrawal": 0, "credit": 0, "additional": 0, "interestRate": 0
        });
        assert!(serde_json::from_value::<DailyReport>(null_required).is_err());
    }

    #[test]
    fn response_support_models_match_exact_casing() {
        let restriction: AccountRestriction = serde_json::from_value(serde_json::json!({
            "accountLogin": 42, "noTrading": true, "noDeposit": false,
            "noWithdraw": false, "closeOnly": true, "maxLot": 10,
            "maxTotalLot": "20", "customSpreadMarkup": 2.5, "customLeverage": 100,
            "aBookOverride": false, "bBookOverride": true, "executionDelayMs": 50,
            "spreadOverrides": {}, "setBy": 7, "setAt": 123, "notes": "reviewed"
        }))
        .unwrap();
        assert_eq!(restriction.account_login, 42);
        assert_eq!(restriction.custom_spread_markup.to_string(), "2.5");

        let permission: PermissionInfo = serde_json::from_value(serde_json::json!({
            "key": "future_permission", "label": "Future", "description": "Extensible",
            "category": "Other", "unknown": null
        }))
        .unwrap();
        assert_eq!(permission.key, "future_permission");

        let error: ApiErrorBody = serde_json::from_value(serde_json::json!({
            "message": "bad request", "code": "MT_RET_ERR_PARAMS", "stackTrace": null
        }))
        .unwrap();
        assert_eq!(error.stack_trace, None);
    }

    #[test]
    fn secret_request_debug_is_redacted_and_explicit_zeroize_clears_passwords() {
        let sentinel = "SENTINEL-secret-password";
        let mut login = ManagerLoginRequest {
            user: "manager".into(),
            password: sentinel.into(),
            server: "srv".into(),
            broker_id: None,
        };
        assert!(!format!("{login:?}").contains(sentinel));
        login.zeroize();
        assert!(login.password.is_empty());

        let mut legacy = CreateAccountRequest {
            master_password: sentinel.into(),
            investor_password: Some(format!("{sentinel}-investor")),
            group: "demo/STD".into(),
            ..Default::default()
        };
        assert!(!format!("{legacy:?}").contains(sentinel));
        legacy.zeroize();
        assert!(legacy.master_password.is_empty());
        assert_eq!(legacy.investor_password.as_deref(), Some(""));

        let mut exact = CreateAccountExactRequest {
            master_password: sentinel.into(),
            investor_password: Some(format!("{sentinel}-investor")),
            group: "demo/STD".into(),
            credit: Some("0.30000000000000004".parse().unwrap()),
            ..Default::default()
        };
        assert!(!format!("{exact:?}").contains(sentinel));
        exact.zeroize();
        assert!(exact.master_password.is_empty());
        assert_eq!(exact.investor_password.as_deref(), Some(""));

        let raw = RawResponse {
            value: serde_json::json!({"token": sentinel}),
        };
        assert!(!format!("{raw:?}").contains(sentinel));
    }
}
