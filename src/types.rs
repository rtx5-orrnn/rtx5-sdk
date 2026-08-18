use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::str::FromStr;
use zeroize::Zeroize;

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
/// This type serializes as a JSON string and is rendered directly into request
/// query values. Construction from floating-point values is intentionally not
/// provided: parse a decimal string or construct a [`rust_decimal::Decimal`]
/// directly so the value never passes through `f64`.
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
        let value = String::deserialize(deserializer)?;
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

impl BalanceAction {
    pub(crate) fn as_query_value(self) -> &'static str {
        match self {
            Self::Deposit => "deposit",
            Self::Withdraw => "withdraw",
            Self::Credit => "credit",
            Self::Correction => "correction",
            Self::Bonus => "bonus",
        }
    }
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
        if let Some(lev) = self.leverage {
            if lev == 0 || lev > MAX_GROUP_LEVERAGE {
                return Err(format!(
                    "leverage must be between 1 and {MAX_GROUP_LEVERAGE}, got {lev}"
                ));
            }
        }
        check_finite_min("spread", self.spread, 0.0)?;
        check_positive("contract_size", self.contract_size)?;
        check_finite_min("margin_call_level", self.margin_call_level, 0.0)?;
        check_finite_min("stop_out_level", self.stop_out_level, 0.0)?;
        if let (Some(mc), Some(so)) = (self.margin_call_level, self.stop_out_level) {
            if so > mc {
                return Err(format!(
                    "stop_out_level ({so}) must not exceed margin_call_level ({mc})"
                ));
            }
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
    if let Some(v) = value {
        if !v.is_finite() || v <= 0.0 {
            return Err(format!("{field} must be a finite value > 0, got {v}"));
        }
    }
    Ok(())
}

fn insert_opt_f64(map: &mut serde_json::Map<String, Value>, key: &str, value: Option<f64>) {
    if let Some(v) = value {
        if let Some(num) = serde_json::Number::from_f64(v) {
            map.insert(key.to_string(), Value::Number(num));
        }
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
