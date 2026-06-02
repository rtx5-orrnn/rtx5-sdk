use crate::client::{Rtx5Client, Session};
use crate::error::{Result, Rtx5Error};
use crate::types::*;
use reqwest::Method;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct AuthApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct AccountsApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct GroupsApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct SymbolsApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct MarketDataApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct TradingApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct FinanceApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct ReportsApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct RawApi {
    client: Rtx5Client,
}

impl Rtx5Client {
    pub fn auth(&self) -> AuthApi {
        AuthApi {
            client: self.clone(),
        }
    }

    pub fn accounts(&self) -> AccountsApi {
        AccountsApi {
            client: self.clone(),
        }
    }

    pub fn groups(&self) -> GroupsApi {
        GroupsApi {
            client: self.clone(),
        }
    }

    pub fn symbols(&self) -> SymbolsApi {
        SymbolsApi {
            client: self.clone(),
        }
    }

    pub fn market_data(&self) -> MarketDataApi {
        MarketDataApi {
            client: self.clone(),
        }
    }

    pub fn trading(&self) -> TradingApi {
        TradingApi {
            client: self.clone(),
        }
    }

    pub fn finance(&self) -> FinanceApi {
        FinanceApi {
            client: self.clone(),
        }
    }

    pub fn reports(&self) -> ReportsApi {
        ReportsApi {
            client: self.clone(),
        }
    }

    pub fn raw(&self) -> RawApi {
        RawApi {
            client: self.clone(),
        }
    }
}

impl AuthApi {
    pub async fn connect_manager(&self, req: ManagerLoginRequest) -> Result<Session> {
        if req.user.is_empty() {
            return Err(Rtx5Error::InvalidInput("manager user is required".into()));
        }
        if req.password.is_empty() {
            return Err(Rtx5Error::InvalidInput(
                "manager password is required".into(),
            ));
        }
        if req.server.is_empty() {
            return Err(Rtx5Error::InvalidInput("server is required".into()));
        }

        let mut query = vec![
            ("user", req.user),
            ("password", req.password),
            ("server", req.server),
        ];
        if let Some(broker_id) = req.broker_id {
            query.push(("broker_id", broker_id));
        }

        let raw = self
            .client
            .request(Method::GET, "/Connect", query, None, None)
            .await?;
        let token = Rtx5Client::token_from_value(&raw)
            .ok_or_else(|| Rtx5Error::MissingToken(raw.to_string()))?;
        let broker_id = Rtx5Client::broker_id_from_value(&raw);
        let session = Session {
            token,
            broker_id,
            raw,
        };
        self.client.save_session(session.clone()).await;
        Ok(session)
    }

    pub async fn login_v2(&self, req: ManagerLoginRequest) -> Result<Session> {
        let body = json!({
            "user": req.user,
            "password": req.password,
            "server": req.server,
            "broker_id": req.broker_id,
        });
        let raw = self
            .client
            .request(
                Method::POST,
                "/api/v2/auth/login",
                Vec::new(),
                Some(body),
                None,
            )
            .await?;
        let token = Rtx5Client::token_from_value(&raw)
            .ok_or_else(|| Rtx5Error::MissingToken(raw.to_string()))?;
        let broker_id = Rtx5Client::broker_id_from_value(&raw);
        let session = Session {
            token,
            broker_id,
            raw,
        };
        self.client.save_session(session.clone()).await;
        Ok(session)
    }
}

impl AccountsApi {
    pub async fn create_trading_account(&self, req: CreateAccountRequest) -> Result<Value> {
        self.client
            .get_with_session("/AccountCreate", account_query(req))
            .await
    }

    pub async fn create_and_deposit(&self, req: CreateAccountAndDepositRequest) -> Result<Value> {
        let mut query = account_query(req.account);
        query.push(("amount", req.amount.to_string()));
        self.client
            .get_with_session("/AccountCreateAndDeposit", query)
            .await
    }

    pub async fn list(&self) -> Result<Value> {
        self.client.get_with_session("/Accounts", Vec::new()).await
    }

    pub async fn details(&self, login: i64) -> Result<Value> {
        self.client
            .get_with_session("/AccountDetails", vec![("login", login.to_string())])
            .await
    }
}

impl GroupsApi {
    pub async fn list(&self) -> Result<Value> {
        self.client.get_with_session("/GroupList", Vec::new()).await
    }

    pub async fn get(&self, group: impl Into<String>) -> Result<Value> {
        self.client
            .get_with_session("/GroupGet", vec![("group", group.into())])
            .await
    }

    pub async fn create_raw(&self, group: Value) -> Result<Value> {
        self.client
            .post_json_with_session("/GroupCreate", Vec::new(), group)
            .await
    }

    pub async fn update_raw(&self, group: Value) -> Result<Value> {
        self.client
            .post_json_with_session("/GroupUpdate", Vec::new(), group)
            .await
    }

    pub async fn delete(&self, group: impl Into<String>) -> Result<Value> {
        self.client
            .get_with_session("/GroupDelete", vec![("group", group.into())])
            .await
    }
}

impl SymbolsApi {
    pub async fn list_for_group(&self, group: impl Into<String>) -> Result<Value> {
        self.client
            .get_with_session("/SymbolList", vec![("group", group.into())])
            .await
    }

    pub async fn all_names(&self) -> Result<Value> {
        self.client
            .get_with_session("/SymbolsList", Vec::new())
            .await
    }

    pub async fn get(&self, symbol: impl Into<String>) -> Result<Value> {
        self.client
            .get_with_session("/SymbolGet", vec![("symbol", symbol.into())])
            .await
    }
}

impl MarketDataApi {
    pub async fn last_tick<I, S>(&self, symbols: I) -> Result<Value>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let query = symbols
            .into_iter()
            .map(|symbol| ("symbols[]", symbol.into()))
            .collect();
        self.client.get_with_session("/TickLast", query).await
    }

    pub async fn candles(
        &self,
        symbol: impl Into<String>,
        range: TimeRangeRequest,
    ) -> Result<Value> {
        self.client
            .get_with_session(
                "/ChartRequest",
                vec![
                    ("symbol", symbol.into()),
                    ("from", range.from),
                    ("to", range.to),
                ],
            )
            .await
    }

    pub async fn tick_history(
        &self,
        symbol: impl Into<String>,
        range: TimeRangeRequest,
    ) -> Result<Value> {
        self.client
            .get_with_session(
                "/TickHistory",
                vec![
                    ("symbol", symbol.into()),
                    ("from", range.from),
                    ("to", range.to),
                ],
            )
            .await
    }
}

impl TradingApi {
    pub async fn send_order(&self, req: OrderSendRequest) -> Result<Value> {
        let mut query = vec![
            ("login", req.login.to_string()),
            ("symbol", req.symbol),
            ("operation", req.operation),
            ("lots", req.lots.to_string()),
        ];
        push_opt_f64(&mut query, "price", req.price);
        push_opt_f64(&mut query, "stoploss", req.stop_loss);
        push_opt_f64(&mut query, "takeprofit", req.take_profit);
        self.client.get_with_session("/OrderSend", query).await
    }

    pub async fn close_order(&self, req: OrderCloseRequest) -> Result<Value> {
        let mut query = vec![
            ("login", req.login.to_string()),
            ("ticket", req.ticket.to_string()),
        ];
        push_opt_f64(&mut query, "lots", req.lots);
        self.client.get_with_session("/OrderClose", query).await
    }

    pub async fn modify_order(&self, req: OrderModifyRequest) -> Result<Value> {
        let mut query = vec![
            ("login", req.login.to_string()),
            ("ticket", req.ticket.to_string()),
        ];
        push_opt_f64(&mut query, "price", req.price);
        push_opt_f64(&mut query, "stoploss", req.stop_loss);
        push_opt_f64(&mut query, "takeprofit", req.take_profit);
        self.client.get_with_session("/OrderModify", query).await
    }

    pub async fn positions(&self, login: i64) -> Result<Value> {
        self.client
            .get_with_session("/Positions", vec![("login", login.to_string())])
            .await
    }

    pub async fn orders(&self, login: i64) -> Result<Value> {
        self.client
            .get_with_session("/Orders", vec![("login", login.to_string())])
            .await
    }
}

impl FinanceApi {
    pub async fn deposit(&self, login: i64, amount: f64, comment: Option<String>) -> Result<Value> {
        let mut query = vec![("login", login.to_string()), ("amount", amount.to_string())];
        push_opt_string(&mut query, "comment", comment);
        self.client.get_with_session("/Deposit", query).await
    }

    pub async fn adjust_balance(&self, req: BalanceAdjustmentRequest) -> Result<Value> {
        let mut query = vec![
            ("login", req.login.to_string()),
            ("amount", req.amount.to_string()),
            ("action", req.action.as_query_value().to_string()),
        ];
        push_opt_string(&mut query, "comment", req.comment);
        self.client
            .get_with_session("/BalanceAdjustment", query)
            .await
    }

    pub async fn withdraw(
        &self,
        login: i64,
        amount: f64,
        comment: Option<String>,
    ) -> Result<Value> {
        self.adjust_balance(BalanceAdjustmentRequest {
            login,
            amount,
            action: BalanceAction::Withdraw,
            comment,
        })
        .await
    }
}

impl ReportsApi {
    pub async fn deal_history(&self, req: LoginTimeRangeRequest) -> Result<Value> {
        self.client
            .get_with_session(
                "/DealHistory",
                vec![
                    ("login", req.login.to_string()),
                    ("from", req.from),
                    ("to", req.to),
                ],
            )
            .await
    }

    pub async fn daily_for_login(&self, req: LoginTimeRangeRequest) -> Result<Value> {
        self.client
            .get_with_session(
                "/DailyRequest",
                vec![
                    ("login", req.login.to_string()),
                    ("from", req.from),
                    ("to", req.to),
                ],
            )
            .await
    }

    pub async fn daily_for_group(&self, req: GroupTimeRangeRequest) -> Result<Value> {
        self.client
            .get_with_session(
                "/DailyRequestByGroup",
                vec![("group", req.group), ("from", req.from), ("to", req.to)],
            )
            .await
    }
}

impl RawApi {
    pub async fn get(&self, path: &str, query: Vec<(&str, String)>) -> Result<Value> {
        self.client.get_with_session(path, query).await
    }

    pub async fn post_json(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
        body: Value,
    ) -> Result<Value> {
        self.client.post_json_with_session(path, query, body).await
    }
}

fn account_query(req: CreateAccountRequest) -> Vec<(&'static str, String)> {
    let mut query = vec![("master_pass", req.master_password), ("Group", req.group)];
    push_opt_string(&mut query, "investor_pass", req.investor_password);
    push_opt_u32(&mut query, "Leverage", req.leverage);
    push_opt_string(&mut query, "FirstName", req.first_name);
    push_opt_string(&mut query, "LastName", req.last_name);
    push_opt_string(&mut query, "Email", req.email);
    push_opt_string(&mut query, "Phone", req.phone);
    push_opt_string(&mut query, "Country", req.country);
    push_opt_string(&mut query, "City", req.city);
    push_opt_string(&mut query, "Address", req.address);
    push_opt_string(&mut query, "ZipCode", req.zip_code);
    push_opt_string(&mut query, "Company", req.company);
    push_opt_string(&mut query, "Comment", req.comment);
    push_opt_string(&mut query, "Currency", req.currency);
    push_opt_f64(&mut query, "Credit", req.credit);
    push_opt_string(&mut query, "Status", req.status);
    if let Some(mode) = req.account_mode {
        query.push(("AccountMode", mode.as_query_value().to_string()));
    }
    push_opt_f64(&mut query, "MarginCallLevel", req.margin_call_level);
    push_opt_f64(&mut query, "StopOutLevel", req.stop_out_level);
    push_opt_f64(&mut query, "CommissionRate", req.commission_rate);
    push_opt_bool(&mut query, "SwapFree", req.swap_free);
    push_opt_bool(
        &mut query,
        "NegativeBalanceProtection",
        req.negative_balance_protection,
    );
    push_opt_string(&mut query, "MQID", req.mqid);
    query
}

fn push_opt_string(
    query: &mut Vec<(&'static str, String)>,
    key: &'static str,
    value: Option<String>,
) {
    if let Some(value) = value {
        query.push((key, value));
    }
}

fn push_opt_u32(query: &mut Vec<(&'static str, String)>, key: &'static str, value: Option<u32>) {
    if let Some(value) = value {
        query.push((key, value.to_string()));
    }
}

fn push_opt_f64(query: &mut Vec<(&'static str, String)>, key: &'static str, value: Option<f64>) {
    if let Some(value) = value {
        query.push((key, value.to_string()));
    }
}

fn push_opt_bool(query: &mut Vec<(&'static str, String)>, key: &'static str, value: Option<bool>) {
    if let Some(value) = value {
        query.push((key, value.to_string()));
    }
}
