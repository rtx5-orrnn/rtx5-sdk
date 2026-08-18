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
    fn validate_login(req: &ManagerLoginRequest) -> Result<()> {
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
        Ok(())
    }

    /// Secure default login: posts the credentials in the request body so the
    /// manager password never appears in a URL/query string.
    pub async fn login_v2(&self, req: ManagerLoginRequest) -> Result<Session> {
        Self::validate_login(&req)?;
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
                Default::default(),
            )
            .await?;
        self.finish_login(raw).await
    }

    /// Legacy `GET /Connect` login. **Deprecated:** the manager password is sent
    /// in the query string. Retained only for backends that have not migrated to
    /// [`login_v2`](Self::login_v2); prefer [`Rtx5Client::connect`].
    #[deprecated(note = "sends the manager password in the URL; use login_v2/connect instead")]
    pub async fn connect_manager_legacy(&self, req: ManagerLoginRequest) -> Result<Session> {
        Self::validate_login(&req)?;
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
            .request(
                Method::GET,
                "/Connect",
                query,
                None,
                None,
                Default::default(),
            )
            .await?;
        self.finish_login(raw).await
    }

    async fn finish_login(&self, raw: Value) -> Result<Session> {
        // Never stringify the raw login body into an error — it may carry the
        // session token (SECURITY.md: do not log tokens).
        let token = Rtx5Client::token_from_value(&raw).ok_or(Rtx5Error::MissingToken)?;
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
        self.create_trading_account_with_idempotency_key(req, None)
            .await
    }

    /// Same as [`create_trading_account`](Self::create_trading_account) but lets the
    /// caller supply a stable `Idempotency-Key`.
    ///
    /// Thread one stable key across caller-level retries of the *same logical*
    /// account creation to reuse the same header value. `None` generates a fresh
    /// key on each call. Backend de-duplication semantics are unverified.
    pub async fn create_trading_account_with_idempotency_key(
        &self,
        req: CreateAccountRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let query = account_query(req)?;
        self.client
            .get_with_session_idempotent("/AccountCreate", query, idempotency_key)
            .await
    }

    /// Exact-decimal counterpart to [`create_trading_account`](Self::create_trading_account).
    pub async fn create_trading_account_exact(
        &self,
        req: CreateAccountExactRequest,
    ) -> Result<Value> {
        self.create_trading_account_exact_with_idempotency_key(req, None)
            .await
    }

    pub async fn create_trading_account_exact_with_idempotency_key(
        &self,
        req: CreateAccountExactRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let query = account_exact_query(req)?;
        self.client
            .get_with_session_idempotent("/AccountCreate", query, idempotency_key)
            .await
    }

    pub async fn create_and_deposit(&self, req: CreateAccountAndDepositRequest) -> Result<Value> {
        self.create_and_deposit_with_idempotency_key(req, None)
            .await
    }

    /// Same as [`create_and_deposit`](Self::create_and_deposit) but lets the caller
    /// supply a stable `Idempotency-Key` so caller-level retries reuse the same
    /// header value. Backend de-duplication semantics are unverified. See
    /// [`create_trading_account_with_idempotency_key`](Self::create_trading_account_with_idempotency_key).
    pub async fn create_and_deposit_with_idempotency_key(
        &self,
        req: CreateAccountAndDepositRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let amount = require_positive_amount("amount", req.amount)?;
        let mut query = account_query(req.account)?;
        query.push(("amount", format_amount(amount)));
        self.client
            .get_with_session_idempotent("/AccountCreateAndDeposit", query, idempotency_key)
            .await
    }

    /// Exact-decimal counterpart to [`create_and_deposit`](Self::create_and_deposit).
    pub async fn create_and_deposit_exact(
        &self,
        req: CreateAccountAndDepositExactRequest,
    ) -> Result<Value> {
        self.create_and_deposit_exact_with_idempotency_key(req, None)
            .await
    }

    pub async fn create_and_deposit_exact_with_idempotency_key(
        &self,
        req: CreateAccountAndDepositExactRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        require_positive_decimal("amount", req.amount)?;
        let mut query = account_exact_query(req.account)?;
        query.push(("amount", req.amount.to_string()));
        self.client
            .get_with_session_idempotent("/AccountCreateAndDeposit", query, idempotency_key)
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

    /// Create a trading group from a validated [`GroupConfig`].
    ///
    /// Leverage/spread/contract-size/levels are range-checked before the request
    /// is sent (see [`GroupConfig::validate`]).
    pub async fn create(&self, config: GroupConfig) -> Result<Value> {
        let body = group_body(&config)?;
        self.client
            .post_json_with_session("/GroupCreate", Vec::new(), body)
            .await
    }

    /// Update a trading group from a validated [`GroupConfig`].
    pub async fn update(&self, config: GroupConfig) -> Result<Value> {
        let body = group_body(&config)?;
        self.client
            .post_json_with_session("/GroupUpdate", Vec::new(), body)
            .await
    }

    /// Escape hatch: forward an arbitrary JSON body to `/GroupCreate`.
    ///
    /// **Deprecated:** bypasses all leverage/spread/contract bounds. Prefer
    /// [`create`](Self::create) with a typed [`GroupConfig`].
    #[deprecated(note = "unvalidated; use GroupsApi::create with a GroupConfig")]
    pub async fn create_raw(&self, group: Value) -> Result<Value> {
        self.client
            .post_json_with_session("/GroupCreate", Vec::new(), group)
            .await
    }

    /// Escape hatch: forward an arbitrary JSON body to `/GroupUpdate`.
    ///
    /// **Deprecated:** bypasses all leverage/spread/contract bounds. Prefer
    /// [`update`](Self::update) with a typed [`GroupConfig`].
    #[deprecated(note = "unvalidated; use GroupsApi::update with a GroupConfig")]
    pub async fn update_raw(&self, group: Value) -> Result<Value> {
        self.client
            .post_json_with_session("/GroupUpdate", Vec::new(), group)
            .await
    }

    pub async fn delete(&self, group: impl Into<String>) -> Result<Value> {
        self.client
            .get_with_session_no_replay("/GroupDelete", vec![("group", group.into())])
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
        self.send_order_with_idempotency_key(req, None).await
    }

    /// Same as [`send_order`](Self::send_order) but lets the caller supply a stable
    /// `Idempotency-Key`. Reuse one key for caller-level retries of the *same*
    /// logical order send to reuse the header value. `None` generates a fresh key
    /// on each call. Backend de-duplication semantics are unverified.
    pub async fn send_order_with_idempotency_key(
        &self,
        req: OrderSendRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let lots = require_positive_lots("lots", req.lots)?;
        let price = require_opt_finite("price", req.price)?;
        let stop_loss = require_opt_finite("stoploss", req.stop_loss)?;
        let take_profit = require_opt_finite("takeprofit", req.take_profit)?;
        let mut query = vec![
            ("login", req.login.to_string()),
            ("symbol", req.symbol),
            ("operation", req.operation),
            ("lots", format_amount(lots)),
        ];
        push_opt_f64(&mut query, "price", price);
        push_opt_f64(&mut query, "stoploss", stop_loss);
        push_opt_f64(&mut query, "takeprofit", take_profit);
        // State-changing order entry: attach the caller-supplied or generated
        // idempotency-key. Backend de-duplication semantics are unverified.
        self.client
            .get_with_session_idempotent("/OrderSend", query, idempotency_key)
            .await
    }

    pub async fn send_order_exact(&self, req: OrderSendExactRequest) -> Result<Value> {
        self.send_order_exact_with_idempotency_key(req, None).await
    }

    pub async fn send_order_exact_with_idempotency_key(
        &self,
        req: OrderSendExactRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        require_positive_decimal("lots", req.lots)?;
        let mut query = vec![
            ("login", req.login.to_string()),
            ("symbol", req.symbol),
            ("operation", req.operation),
            ("lots", req.lots.to_string()),
        ];
        push_opt_decimal(&mut query, "price", req.price);
        push_opt_decimal(&mut query, "stoploss", req.stop_loss);
        push_opt_decimal(&mut query, "takeprofit", req.take_profit);
        self.client
            .get_with_session_idempotent("/OrderSend", query, idempotency_key)
            .await
    }

    pub async fn close_order(&self, req: OrderCloseRequest) -> Result<Value> {
        self.close_order_with_idempotency_key(req, None).await
    }

    /// Same as [`close_order`](Self::close_order) but lets the caller supply a stable
    /// `Idempotency-Key`. Reusing a caller-supplied key reuses the header value;
    /// backend de-duplication semantics are unverified.
    pub async fn close_order_with_idempotency_key(
        &self,
        req: OrderCloseRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let lots = req
            .lots
            .map(|l| require_positive_lots("lots", l))
            .transpose()?;
        let mut query = vec![
            ("login", req.login.to_string()),
            ("ticket", req.ticket.to_string()),
        ];
        push_opt_f64(&mut query, "lots", lots);
        self.client
            .get_with_session_idempotent("/OrderClose", query, idempotency_key)
            .await
    }

    pub async fn close_order_exact(&self, req: OrderCloseExactRequest) -> Result<Value> {
        self.close_order_exact_with_idempotency_key(req, None).await
    }

    pub async fn close_order_exact_with_idempotency_key(
        &self,
        req: OrderCloseExactRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        if let Some(lots) = req.lots {
            require_positive_decimal("lots", lots)?;
        }
        let mut query = vec![
            ("login", req.login.to_string()),
            ("ticket", req.ticket.to_string()),
        ];
        push_opt_decimal(&mut query, "lots", req.lots);
        self.client
            .get_with_session_idempotent("/OrderClose", query, idempotency_key)
            .await
    }

    pub async fn modify_order(&self, req: OrderModifyRequest) -> Result<Value> {
        self.modify_order_with_idempotency_key(req, None).await
    }

    /// Same as [`modify_order`](Self::modify_order) but lets the caller supply a
    /// stable `Idempotency-Key`. Reusing a caller-supplied key reuses the header
    /// value; backend de-duplication semantics are unverified.
    pub async fn modify_order_with_idempotency_key(
        &self,
        req: OrderModifyRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let price = require_opt_finite("price", req.price)?;
        let stop_loss = require_opt_finite("stoploss", req.stop_loss)?;
        let take_profit = require_opt_finite("takeprofit", req.take_profit)?;
        let mut query = vec![
            ("login", req.login.to_string()),
            ("ticket", req.ticket.to_string()),
        ];
        push_opt_f64(&mut query, "price", price);
        push_opt_f64(&mut query, "stoploss", stop_loss);
        push_opt_f64(&mut query, "takeprofit", take_profit);
        self.client
            .get_with_session_idempotent("/OrderModify", query, idempotency_key)
            .await
    }

    pub async fn modify_order_exact(&self, req: OrderModifyExactRequest) -> Result<Value> {
        self.modify_order_exact_with_idempotency_key(req, None)
            .await
    }

    pub async fn modify_order_exact_with_idempotency_key(
        &self,
        req: OrderModifyExactRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let mut query = vec![
            ("login", req.login.to_string()),
            ("ticket", req.ticket.to_string()),
        ];
        push_opt_decimal(&mut query, "price", req.price);
        push_opt_decimal(&mut query, "stoploss", req.stop_loss);
        push_opt_decimal(&mut query, "takeprofit", req.take_profit);
        self.client
            .get_with_session_idempotent("/OrderModify", query, idempotency_key)
            .await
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
        self.deposit_with_idempotency_key(login, amount, comment, None)
            .await
    }

    /// Same as [`deposit`](Self::deposit) but lets the caller supply a stable
    /// `Idempotency-Key`.
    ///
    /// Thread one stable key across caller-level retries of the *same logical*
    /// deposit to reuse the same header value. `None` generates a fresh key on
    /// each call. Backend de-duplication semantics are unverified.
    pub async fn deposit_with_idempotency_key(
        &self,
        login: i64,
        amount: f64,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let amount = require_positive_amount("amount", amount)?;
        let mut query = vec![
            ("login", login.to_string()),
            ("amount", format_amount(amount)),
        ];
        push_opt_string(&mut query, "comment", comment);
        // State-changing money movement: attach the caller-supplied or generated
        // Idempotency-Key. Backend de-duplication semantics are unverified.
        self.client
            .get_with_session_idempotent("/Deposit", query, idempotency_key)
            .await
    }

    pub async fn deposit_exact(
        &self,
        login: i64,
        amount: DecimalValue,
        comment: Option<String>,
    ) -> Result<Value> {
        self.deposit_exact_with_idempotency_key(login, amount, comment, None)
            .await
    }

    pub async fn deposit_exact_with_idempotency_key(
        &self,
        login: i64,
        amount: DecimalValue,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        require_positive_decimal("amount", amount)?;
        let mut query = vec![("login", login.to_string()), ("amount", amount.to_string())];
        push_opt_string(&mut query, "comment", comment);
        self.client
            .get_with_session_idempotent("/Deposit", query, idempotency_key)
            .await
    }

    pub async fn adjust_balance(&self, req: BalanceAdjustmentRequest) -> Result<Value> {
        self.adjust_balance_with_idempotency_key(req, None).await
    }

    /// Same as [`adjust_balance`](Self::adjust_balance) but lets the caller supply a
    /// stable `Idempotency-Key`. Reusing a caller-supplied key reuses the header
    /// value; backend de-duplication semantics are unverified. See
    /// [`deposit_with_idempotency_key`](Self::deposit_with_idempotency_key).
    pub async fn adjust_balance_with_idempotency_key(
        &self,
        req: BalanceAdjustmentRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        let amount = require_positive_amount("amount", req.amount)?;
        let mut query = vec![
            ("login", req.login.to_string()),
            ("amount", format_amount(amount)),
            ("action", req.action.as_query_value().to_string()),
        ];
        push_opt_string(&mut query, "comment", req.comment);
        self.client
            .get_with_session_idempotent("/BalanceAdjustment", query, idempotency_key)
            .await
    }

    pub async fn adjust_balance_exact(&self, req: BalanceAdjustmentExactRequest) -> Result<Value> {
        self.adjust_balance_exact_with_idempotency_key(req, None)
            .await
    }

    pub async fn adjust_balance_exact_with_idempotency_key(
        &self,
        req: BalanceAdjustmentExactRequest,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        require_positive_decimal("amount", req.amount)?;
        let mut query = vec![
            ("login", req.login.to_string()),
            ("amount", req.amount.to_string()),
            ("action", req.action.as_query_value().to_string()),
        ];
        push_opt_string(&mut query, "comment", req.comment);
        self.client
            .get_with_session_idempotent("/BalanceAdjustment", query, idempotency_key)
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

    /// Same as [`withdraw`](Self::withdraw) but lets the caller supply a stable
    /// `Idempotency-Key`. Reusing a caller-supplied key reuses the header value;
    /// backend de-duplication semantics are unverified.
    pub async fn withdraw_with_idempotency_key(
        &self,
        login: i64,
        amount: f64,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        self.adjust_balance_with_idempotency_key(
            BalanceAdjustmentRequest {
                login,
                amount,
                action: BalanceAction::Withdraw,
                comment,
            },
            idempotency_key,
        )
        .await
    }

    pub async fn withdraw_exact(
        &self,
        login: i64,
        amount: DecimalValue,
        comment: Option<String>,
    ) -> Result<Value> {
        self.withdraw_exact_with_idempotency_key(login, amount, comment, None)
            .await
    }

    pub async fn withdraw_exact_with_idempotency_key(
        &self,
        login: i64,
        amount: DecimalValue,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        self.adjust_balance_exact_with_idempotency_key(
            BalanceAdjustmentExactRequest {
                login,
                amount,
                action: BalanceAction::Withdraw,
                comment,
            },
            idempotency_key,
        )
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
        self.client.get_with_session_no_replay(path, query).await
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

fn account_query(req: CreateAccountRequest) -> Result<Vec<(&'static str, String)>> {
    if req.master_password.is_empty() {
        return Err(Rtx5Error::InvalidInput(
            "master_password is required".into(),
        ));
    }
    if req.group.is_empty() {
        return Err(Rtx5Error::InvalidInput("group is required".into()));
    }
    let credit = require_opt_finite("Credit", req.credit)?;
    let margin_call_level = require_opt_finite("MarginCallLevel", req.margin_call_level)?;
    let stop_out_level = require_opt_finite("StopOutLevel", req.stop_out_level)?;
    let commission_rate = require_opt_finite("CommissionRate", req.commission_rate)?;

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
    push_opt_f64(&mut query, "Credit", credit);
    push_opt_string(&mut query, "Status", req.status);
    if let Some(mode) = req.account_mode {
        query.push(("AccountMode", mode.as_query_value().to_string()));
    }
    push_opt_f64(&mut query, "MarginCallLevel", margin_call_level);
    push_opt_f64(&mut query, "StopOutLevel", stop_out_level);
    push_opt_f64(&mut query, "CommissionRate", commission_rate);
    push_opt_bool(&mut query, "SwapFree", req.swap_free);
    push_opt_bool(
        &mut query,
        "NegativeBalanceProtection",
        req.negative_balance_protection,
    );
    push_opt_string(&mut query, "MQID", req.mqid);
    Ok(query)
}

fn account_exact_query(req: CreateAccountExactRequest) -> Result<Vec<(&'static str, String)>> {
    if req.master_password.is_empty() {
        return Err(Rtx5Error::InvalidInput(
            "master_password is required".into(),
        ));
    }
    if req.group.is_empty() {
        return Err(Rtx5Error::InvalidInput("group is required".into()));
    }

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
    push_opt_decimal(&mut query, "Credit", req.credit);
    push_opt_string(&mut query, "Status", req.status);
    if let Some(mode) = req.account_mode {
        query.push(("AccountMode", mode.as_query_value().to_string()));
    }
    push_opt_decimal(&mut query, "MarginCallLevel", req.margin_call_level);
    push_opt_decimal(&mut query, "StopOutLevel", req.stop_out_level);
    push_opt_decimal(&mut query, "CommissionRate", req.commission_rate);
    push_opt_bool(&mut query, "SwapFree", req.swap_free);
    push_opt_bool(
        &mut query,
        "NegativeBalanceProtection",
        req.negative_balance_protection,
    );
    push_opt_string(&mut query, "MQID", req.mqid);
    Ok(query)
}

/// Validate a [`GroupConfig`] and turn it into a JSON request body.
fn group_body(config: &GroupConfig) -> Result<Value> {
    config.validate().map_err(Rtx5Error::InvalidInput)?;
    Ok(Value::Object(config.to_body()))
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
        query.push((key, format_amount(value)));
    }
}

fn push_opt_decimal(
    query: &mut Vec<(&'static str, String)>,
    key: &'static str,
    value: Option<DecimalValue>,
) {
    if let Some(value) = value {
        query.push((key, value.to_string()));
    }
}

/// Number of decimal places retained when serializing a money/price/lot `f64`.
///
/// 8 places covers FX 5-digit pricing, metal/crypto precision, and fractional lot
/// sizes with margin to spare, while being far below the point where IEEE-754
/// round-trip noise appears for realistic broker values.
const MONEY_DECIMAL_PLACES: usize = 8;

/// Serialize a finite `f64` money/price/lot value to a clean decimal string,
/// stripping IEEE-754 representation noise (deployment-kit+sdk-F04).
///
/// `f64::to_string()` is shortest-round-trip, so a value produced by accumulated
/// CRM arithmetic such as `0.1 + 0.2` would otherwise reach the wire as
/// `0.30000000000000004`, and `100.00000000000001` as-is. Formatting at a fixed,
/// bounded precision and then trimming trailing zeros (and any bare decimal point)
/// collapses that noise back to `0.3` / `100` without altering the intended value
/// for any realistic broker amount. Non-finite inputs are already rejected upstream
/// by `require_finite`/`require_positive_*` before reaching serialization.
pub(crate) fn format_amount(value: f64) -> String {
    // Render at fixed precision (e.g. "0.30000000", "100.00000000", "-0.00000000").
    let mut s = format!("{value:.*}", MONEY_DECIMAL_PLACES);
    if s.contains('.') {
        // Drop trailing fractional zeros, then a now-bare trailing '.'.
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    // Normalize values that round to zero (incl. "-0" / a lone "-" left after
    // trimming "-0.00000000") to a canonical "0" with no sign.
    if s.is_empty() || s == "-" || s == "-0" {
        return "0".to_string();
    }
    s
}

fn push_opt_bool(query: &mut Vec<(&'static str, String)>, key: &'static str, value: Option<bool>) {
    if let Some(value) = value {
        query.push((key, value.to_string()));
    }
}

/// Reject non-finite numbers (`NaN`, `inf`, `-inf`) before they are serialized
/// into a query/body, where they would otherwise become the literal strings
/// `"NaN"`/`"inf"` and silently corrupt a money/price field.
pub(crate) fn require_finite(field: &'static str, value: f64) -> Result<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(Rtx5Error::InvalidInput(format!(
            "{field} must be a finite number, got {value}"
        )))
    }
}

/// Validate a monetary amount: must be finite and strictly positive.
pub(crate) fn require_positive_amount(field: &'static str, value: f64) -> Result<f64> {
    let value = require_finite(field, value)?;
    if value > 0.0 {
        Ok(value)
    } else {
        Err(Rtx5Error::InvalidInput(format!(
            "{field} must be greater than zero, got {value}"
        )))
    }
}

/// Validate an optional finite number (e.g. price/SL/TP) when present.
pub(crate) fn require_opt_finite(field: &'static str, value: Option<f64>) -> Result<Option<f64>> {
    value.map(|v| require_finite(field, v)).transpose()
}

/// Validate a lot size: must be finite and strictly positive.
pub(crate) fn require_positive_lots(field: &'static str, value: f64) -> Result<f64> {
    require_positive_amount(field, value)
}

fn require_positive_decimal(field: &'static str, value: DecimalValue) -> Result<DecimalValue> {
    if value.is_positive() {
        Ok(value)
    } else {
        Err(Rtx5Error::InvalidInput(format!(
            "{field} must be greater than zero, got {value}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    // deploy-sdk-14: NaN/inf are rejected, not stringified into the query.
    #[test]
    fn require_finite_rejects_non_finite() {
        assert!(require_finite("x", f64::NAN).is_err());
        assert!(require_finite("x", f64::INFINITY).is_err());
        assert!(require_finite("x", f64::NEG_INFINITY).is_err());
        assert_eq!(require_finite("x", 1.5).unwrap(), 1.5);
    }

    // deploy-sdk-14: monetary amounts must be finite and strictly positive.
    #[test]
    fn require_positive_amount_rejects_zero_and_negative() {
        assert!(require_positive_amount("amount", 0.0).is_err());
        assert!(require_positive_amount("amount", -5.0).is_err());
        assert!(require_positive_amount("amount", f64::NAN).is_err());
        assert_eq!(require_positive_amount("amount", 10.0).unwrap(), 10.0);
    }

    #[test]
    fn require_opt_finite_passes_none_and_finite() {
        assert_eq!(require_opt_finite("p", None).unwrap(), None);
        assert_eq!(require_opt_finite("p", Some(2.0)).unwrap(), Some(2.0));
        assert!(require_opt_finite("p", Some(f64::INFINITY)).is_err());
    }

    // deploy-sdk-14: account_query rejects a non-finite credit/level.
    #[test]
    fn account_query_rejects_non_finite_credit() {
        let req = CreateAccountRequest {
            master_password: "pw".into(),
            group: "demo/STD".into(),
            credit: Some(f64::NAN),
            ..Default::default()
        };
        assert!(account_query(req).is_err());
    }

    #[test]
    fn account_query_requires_master_password_and_group() {
        let mut req = CreateAccountRequest {
            master_password: String::new(),
            group: "demo/STD".into(),
            ..Default::default()
        };
        assert!(account_query(req.clone()).is_err());
        req.master_password = "pw".into();
        req.group = String::new();
        assert!(account_query(req).is_err());
    }

    // deploy-sdk-19: group_body validates leverage/spread bounds before sending.
    #[test]
    fn group_body_validates_bounds() {
        let mut cfg = GroupConfig::new("demo/STD");
        cfg.leverage = Some(0);
        assert!(group_body(&cfg).is_err());
        cfg.leverage = Some(MAX_GROUP_LEVERAGE + 1);
        assert!(group_body(&cfg).is_err());
        cfg.leverage = Some(100);
        cfg.spread = Some(-1.0);
        assert!(group_body(&cfg).is_err());
        cfg.spread = Some(1.5);
        cfg.contract_size = Some(0.0);
        assert!(group_body(&cfg).is_err());
        cfg.contract_size = Some(100000.0);
        let body = group_body(&cfg).unwrap();
        assert_eq!(body["name"], "demo/STD");
        assert_eq!(body["leverage"], 100);
    }

    // deploy-sdk-19: stop-out must not exceed margin-call.
    #[test]
    fn group_body_rejects_stopout_above_margincall() {
        let mut cfg = GroupConfig::new("demo/STD");
        cfg.margin_call_level = Some(50.0);
        cfg.stop_out_level = Some(80.0);
        assert!(group_body(&cfg).is_err());
        cfg.stop_out_level = Some(30.0);
        assert!(group_body(&cfg).is_ok());
    }

    // deployment-kit+sdk-F01: a public API to thread a stable Idempotency-Key
    // across caller-level retries now exists for every money/order/account-create
    // method. A blank caller-supplied key is rejected with InvalidInput *before*
    // any network I/O; a non-blank key flows through to the request path (which then
    // fails with NotConnected only because no session is established in this test).
    // This proves the key is validated and carried, not silently dropped.
    fn offline_client() -> Rtx5Client {
        // Loopback http base needs no opt-in and performs no network in these tests.
        Rtx5Client::new("http://127.0.0.1:65000").unwrap()
    }

    fn unavailable_loopback_url() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{address}")
    }

    fn assert_secret_safe_connect_error(error: &Rtx5Error, secret: &str) {
        let display = error.to_string();
        let debug = format!("{error:?}");
        assert!(
            !display.contains(secret),
            "secret leaked in Display: {display}"
        );
        assert!(!debug.contains(secret), "secret leaked in Debug: {debug}");
        assert!(
            display.contains("http transport error") && display.contains("error sending request"),
            "useful transport diagnostics were lost: {display}"
        );
        match error {
            Rtx5Error::Transport(source) => {
                assert!(
                    source.is_connect(),
                    "connect classification was lost: {source:?}"
                );
                assert!(source.source().is_some(), "transport source chain was lost");
            }
            other => panic!("expected transport error, got {other:?}"),
        }
    }

    #[tokio::test]
    #[allow(deprecated)]
    async fn legacy_connect_transport_error_redacts_manager_password() {
        let secret = "LEGACY_SENTINEL_MANAGER_PASSWORD";
        let client = Rtx5Client::new(unavailable_loopback_url()).unwrap();
        let error = client
            .auth()
            .connect_manager_legacy(ManagerLoginRequest {
                user: "manager".into(),
                password: secret.into(),
                server: "server".into(),
                broker_id: None,
            })
            .await
            .unwrap_err();

        assert_secret_safe_connect_error(&error, secret);
    }

    #[tokio::test]
    async fn account_create_transport_error_redacts_trader_password() {
        let secret = "TRADER_SENTINEL_MASTER_PASSWORD";
        let client = Rtx5Client::new(unavailable_loopback_url()).unwrap();
        client
            .save_session(Session {
                token: "access-token".into(),
                broker_id: None,
                raw: serde_json::json!({"token": "access-token"}),
            })
            .await;
        let error = client
            .accounts()
            .create_trading_account(CreateAccountRequest {
                master_password: secret.into(),
                group: "demo/STD".into(),
                ..Default::default()
            })
            .await
            .unwrap_err();

        assert_secret_safe_connect_error(&error, secret);
    }

    #[tokio::test]
    async fn deposit_with_blank_idempotency_key_is_rejected_before_io() {
        let client = offline_client();
        let err = client
            .finance()
            .deposit_with_idempotency_key(100, 50.0, None, Some("   ".into()))
            .await
            .unwrap_err();
        assert!(matches!(err, Rtx5Error::InvalidInput(_)), "got {err:?}");
    }

    #[tokio::test]
    async fn deposit_with_valid_key_reaches_session_check() {
        let client = offline_client();
        // A non-blank key passes validation; the call then fails only because no
        // session is connected -> the key was accepted and threaded through.
        let err = client
            .finance()
            .deposit_with_idempotency_key(100, 50.0, None, Some("stable-key-123".into()))
            .await
            .unwrap_err();
        assert!(matches!(err, Rtx5Error::NotConnected), "got {err:?}");
    }

    #[tokio::test]
    async fn money_and_order_idempotent_methods_validate_inputs_first() {
        let client = offline_client();
        // Amount/lot validation still runs before the idempotency machinery, even on
        // the *_with_idempotency_key variants (logic preserved).
        assert!(matches!(
            client
                .finance()
                .deposit_with_idempotency_key(1, 0.0, None, Some("k".into()))
                .await
                .unwrap_err(),
            Rtx5Error::InvalidInput(_)
        ));
        assert!(matches!(
            client
                .finance()
                .adjust_balance_with_idempotency_key(
                    BalanceAdjustmentRequest {
                        login: 1,
                        amount: -1.0,
                        action: BalanceAction::Credit,
                        comment: None,
                    },
                    Some("k".into()),
                )
                .await
                .unwrap_err(),
            Rtx5Error::InvalidInput(_)
        ));
        assert!(matches!(
            client
                .trading()
                .send_order_with_idempotency_key(
                    OrderSendRequest {
                        login: 1,
                        symbol: "EURUSD".into(),
                        operation: "buy".into(),
                        lots: 0.0,
                        price: None,
                        stop_loss: None,
                        take_profit: None,
                    },
                    Some("k".into()),
                )
                .await
                .unwrap_err(),
            Rtx5Error::InvalidInput(_)
        ));
    }

    // deployment-kit+sdk-F04: money/price/lot f64 values are serialized without
    // IEEE-754 representation noise. Float arithmetic like 0.1 + 0.2 and
    // 100.00000000000001 must reach the wire as clean decimals, not their noisy
    // shortest-round-trip Display form.
    #[test]
    fn format_amount_strips_float_noise() {
        assert_eq!(format_amount(0.1 + 0.2), "0.3");
        assert_eq!(format_amount(100.000_000_000_000_01), "100");
        assert_eq!(format_amount(100.0), "100");
        assert_eq!(format_amount(0.0), "0");
        assert_eq!(format_amount(1234.5), "1234.5");
        assert_eq!(format_amount(0.01), "0.01");
        // Legitimate sub-cent / FX precision within the 8-place budget is preserved.
        assert_eq!(format_amount(1.234_567_8), "1.2345678");
        // Negative residue must not render as "-0".
        assert_eq!(format_amount(-0.0), "0");
        // A normal negative is unaffected (sign preserved).
        assert_eq!(format_amount(-2.5), "-2.5");
    }

    // deployment-kit+sdk-F04: confirm the serializer is what push_opt_f64 uses, so
    // price/SL/TP/Credit fields are normalized too (not just the money helpers).
    #[test]
    fn push_opt_f64_uses_clean_serialization() {
        let mut q: Vec<(&'static str, String)> = Vec::new();
        push_opt_f64(&mut q, "price", Some(0.1 + 0.2));
        push_opt_f64(&mut q, "skip", None);
        assert_eq!(q, vec![("price", "0.3".to_string())]);
    }

    #[tokio::test]
    async fn create_account_with_blank_idempotency_key_is_rejected_before_io() {
        let client = offline_client();
        let req = CreateAccountRequest {
            master_password: "pw".into(),
            group: "demo/STD".into(),
            ..Default::default()
        };
        let err = client
            .accounts()
            .create_trading_account_with_idempotency_key(req, Some("".into()))
            .await
            .unwrap_err();
        assert!(matches!(err, Rtx5Error::InvalidInput(_)), "got {err:?}");
    }

    #[test]
    fn exact_account_query_preserves_all_decimal_digits_and_optional_values() {
        let query = account_exact_query(CreateAccountExactRequest {
            master_password: "pw".into(),
            group: "demo/STD".into(),
            credit: Some("0.30000000000000004".parse().unwrap()),
            margin_call_level: Some("50.123456789012".parse().unwrap()),
            stop_out_level: Some("-1.25".parse().unwrap()),
            commission_rate: Some("0".parse().unwrap()),
            ..Default::default()
        })
        .unwrap();
        assert!(query.contains(&("Credit", "0.30000000000000004".into())));
        assert!(query.contains(&("MarginCallLevel", "50.123456789012".into())));
        assert!(query.contains(&("StopOutLevel", "-1.25".into())));
        assert!(query.contains(&("CommissionRate", "0".into())));
    }

    #[test]
    fn exact_positive_validation_matches_legacy_amount_and_lot_rules() {
        assert!(require_positive_decimal("amount", "0".parse().unwrap()).is_err());
        assert!(require_positive_decimal("amount", "-0.01".parse().unwrap()).is_err());
        assert!(require_positive_decimal("lots", "0.000000001".parse().unwrap()).is_ok());
    }

    fn one_request_server() -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 4096];
            loop {
                let count = stream.read(&mut buffer).unwrap();
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..count]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}",
                )
                .unwrap();
            String::from_utf8(request).unwrap()
        });
        (format!("http://{address}"), handle)
    }

    #[tokio::test]
    async fn exact_order_wire_preserves_precision_optional_fields_and_idempotency_key() {
        let (base_url, server) = one_request_server();
        let client = Rtx5Client::builder()
            .base_url(base_url)
            .allow_insecure_http(true)
            .build()
            .unwrap();
        client
            .save_session(Session {
                token: "access-token".into(),
                broker_id: None,
                raw: serde_json::json!({"token": "access-token"}),
            })
            .await;
        client
            .trading()
            .send_order_exact_with_idempotency_key(
                OrderSendExactRequest {
                    login: 42,
                    symbol: "EURUSD".into(),
                    operation: "buy".into(),
                    lots: "0.30000000000000004".parse().unwrap(),
                    price: Some("1.234567890123".parse().unwrap()),
                    stop_loss: Some("-1.25".parse().unwrap()),
                    take_profit: None,
                },
                Some("stable-exact-key".into()),
            )
            .await
            .unwrap();

        let request = server.join().unwrap();
        let lower = request.to_ascii_lowercase();
        assert!(request.contains("GET /OrderSend?"));
        assert!(request.contains("lots=0.30000000000000004"));
        assert!(request.contains("price=1.234567890123"));
        assert!(request.contains("stoploss=-1.25") || request.contains("stoploss=%2D1.25"));
        assert!(!request.contains("takeprofit="));
        assert!(lower.contains("idempotency-key: stable-exact-key"));
    }
}
