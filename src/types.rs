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
