use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagerLoginRequest {
    pub user: String,
    pub password: String,
    pub server: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broker_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateAccountAndDepositRequest {
    pub account: CreateAccountRequest,
    pub amount: f64,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawResponse {
    pub value: Value,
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
