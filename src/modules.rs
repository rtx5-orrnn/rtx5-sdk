use crate::client::{Rtx5Client, Session, normalize_idempotency_key};
use crate::error::{Result, Rtx5Error};
use crate::types::*;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct AuthApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct AccountsApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct AccountControlsApi {
    client: Rtx5Client,
}

#[derive(Debug, Clone)]
pub struct UsersApi {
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

    pub fn account_controls(&self) -> AccountControlsApi {
        AccountControlsApi {
            client: self.clone(),
        }
    }

    pub fn users(&self) -> UsersApi {
        UsersApi {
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

    /// Canonical secure login. Credentials are body-only and `broker_id` is not
    /// sent because the `/Connect` handler does not consume it.
    pub async fn login_v2(&self, req: ManagerLoginRequest) -> Result<Session> {
        Self::validate_login(&req)?;
        let body = json!({
            "user": req.user,
            "password": req.password,
            "server": req.server,
        });
        let raw = self
            .client
            .request(
                Method::POST,
                "/Connect",
                Vec::new(),
                Some(body),
                None,
                Default::default(),
            )
            .await?;
        self.finish_login(raw).await
    }

    /// Rotate the current access and refresh token pair atomically.
    pub async fn refresh(&self) -> Result<Session> {
        self.client.refresh_current_session().await
    }

    /// Legacy `GET /Connect` login. **Deprecated:** the manager password is sent
    /// in the query string. Retained only for backends that have not migrated to
    /// [`login_v2`](Self::login_v2); prefer [`Rtx5Client::connect`].
    #[cfg(feature = "insecure-legacy-connect")]
    #[deprecated(note = "insecure compatibility feature; use login_v2/connect instead")]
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

    /// Compatibility overload for callers that previously supplied a key.
    ///
    /// The key is ignored: `/AccountCreate` has no server deduplication contract,
    /// no idempotency header is sent, and account creation is never auto-replayed.
    pub async fn create_trading_account_with_idempotency_key(
        &self,
        req: CreateAccountRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        let body = account_body(account_query(req)?)?;
        self.client
            .post_json_with_session("/AccountCreate", Vec::new(), body)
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

    /// Compatibility overload; the key is ignored because `/AccountCreate`
    /// provides no server-side deduplication and is never auto-replayed.
    pub async fn create_trading_account_exact_with_idempotency_key(
        &self,
        req: CreateAccountExactRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        let body = account_body(account_exact_query(req)?)?;
        self.client
            .post_json_with_session("/AccountCreate", Vec::new(), body)
            .await
    }

    pub async fn create_and_deposit(&self, req: CreateAccountAndDepositRequest) -> Result<Value> {
        self.create_and_deposit_with_idempotency_key(req, None)
            .await
    }

    /// Compatibility overload. The operation is locally unsupported and the key
    /// is never sent because no secure manager transport exists.
    pub async fn create_and_deposit_with_idempotency_key(
        &self,
        _req: CreateAccountAndDepositRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        Err(Rtx5Error::UnsupportedSecureTransport {
            operation: "account create and deposit",
        })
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
        _req: CreateAccountAndDepositExactRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        Err(Rtx5Error::UnsupportedSecureTransport {
            operation: "account create and deposit",
        })
    }

    pub async fn list(&self) -> Result<Value> {
        self.client.get_with_session("/Accounts", Vec::new()).await
    }

    pub async fn details(&self, login: i64) -> Result<AccountDetails> {
        validate_positive_login(login)?;
        decode(
            self.client
                .get_with_session("/AccountDetails", vec![("login", login.to_string())])
                .await?,
            "AccountDetails",
        )
    }

    pub async fn details_many(&self, logins: Vec<i64>) -> Result<Vec<AccountDetails>> {
        validate_unique_logins(&logins, None)?;
        let query = logins
            .into_iter()
            .map(|login| ("login[]", login.to_string()))
            .collect();
        decode(
            self.client
                .get_with_session("/AccountDetailsMany", query)
                .await?,
            "Vec<AccountDetails>",
        )
    }
}

impl AccountControlsApi {
    /// Set broker-scoped restrictions. Requires the server's `edit_accounts`
    /// permission and uses the proven state-changing GET contract without replay.
    pub async fn restrict_set(
        &self,
        request: AccountRestrictionSetRequest,
    ) -> Result<MutationResult> {
        validate_restriction(&request)?;
        let mut query = vec![
            ("login", request.login.to_string()),
            ("no_trading", request.no_trading.to_string()),
            ("no_deposit", request.no_deposit.to_string()),
            ("no_withdraw", request.no_withdraw.to_string()),
            ("close_only", request.close_only.to_string()),
            ("a_book_override", request.a_book_override.to_string()),
            ("b_book_override", request.b_book_override.to_string()),
        ];
        push_optional(&mut query, "max_lot", request.max_lot);
        push_optional(&mut query, "max_total_lot", request.max_total_lot);
        push_optional(&mut query, "spread_markup", request.spread_markup);
        push_optional(&mut query, "custom_leverage", request.custom_leverage);
        push_optional(&mut query, "execution_delay_ms", request.execution_delay_ms);
        if let Some(comment) = request.comment {
            query.push(("comment", comment));
        }
        let result: MutationResult = decode(
            self.client
                .get_with_session_no_replay("/AccountRestrictSet", query)
                .await?,
            "MutationResult",
        )?;
        if result.updated != Some(true) || result.cleared.is_some() {
            return Err(Rtx5Error::InvalidInput(
                "AccountRestrictSet returned an unexpected success body".into(),
            ));
        }
        Ok(result)
    }

    /// Read restrictions. Requires the server's `view_accounts` permission and
    /// uses the safe-read refresh/retry policy.
    pub async fn restrict_get(&self, login: i64) -> Result<AccountRestriction> {
        validate_positive_login(login)?;
        decode(
            self.client
                .get_with_session("/AccountRestrictGet", vec![("login", login.to_string())])
                .await?,
            "AccountRestriction",
        )
    }

    /// Clear restrictions. Requires `edit_accounts` and is never replayed.
    pub async fn restrict_clear(&self, login: i64) -> Result<MutationResult> {
        validate_positive_login(login)?;
        let result: MutationResult = decode(
            self.client
                .get_with_session_no_replay(
                    "/AccountRestrictClear",
                    vec![("login", login.to_string())],
                )
                .await?,
            "MutationResult",
        )?;
        if result.cleared != Some(true) || result.updated.is_some() {
            return Err(Rtx5Error::InvalidInput(
                "AccountRestrictClear returned an unexpected success body".into(),
            ));
        }
        Ok(result)
    }
}

impl UsersApi {
    /// Change a master or investor password via the secure POST contract.
    /// Requires `manage_accounts`; the mutation is never replayed.
    pub async fn password_change(
        &self,
        request: PasswordChangeRequest,
    ) -> Result<PasswordChangeResult> {
        validate_positive_login(request.login)?;
        if request.password.expose_secret().is_empty() {
            return Err(Rtx5Error::InvalidInput("password is required".into()));
        }
        let body = json!({
            "login": request.login,
            "password": request.password.expose_secret(),
            "type": request.kind.as_wire_value(),
        });
        let response = self
            .client
            .post_json_with_session_secret("/UserPasswordChange", body)
            .await?;
        let is_ok = response == Value::String("OK".into())
            || response.get("raw").and_then(Value::as_str) == Some("OK");
        if is_ok {
            Ok(PasswordChangeResult)
        } else {
            Err(Rtx5Error::InvalidInput(
                "UserPasswordChange returned an unexpected success body".into(),
            ))
        }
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
    pub async fn last_tick<I, S>(&self, symbols: I) -> Result<Vec<Tick>>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let query = symbols
            .into_iter()
            .map(|symbol| ("symbols[]", symbol.into()))
            .collect();
        decode(
            self.client.get_with_session("/TickLast", query).await?,
            "Vec<Tick>",
        )
    }

    pub async fn candles(
        &self,
        symbol: impl Into<String>,
        range: TimeRangeRequest,
    ) -> Result<Vec<Candle>> {
        decode(
            self.client
                .get_with_session(
                    "/ChartRequest",
                    vec![
                        ("symbol", symbol.into()),
                        ("from", range.from),
                        ("to", range.to),
                    ],
                )
                .await?,
            "Vec<Candle>",
        )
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

    /// Compatibility overload retained for source stability.
    ///
    /// Order send is locally unsupported until the manager API provides a secure
    /// POST contract. This method returns `UnsupportedSecureTransport` without
    /// sending the request or the supplied key.
    pub async fn send_order_with_idempotency_key(
        &self,
        _req: OrderSendRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        Err(Rtx5Error::UnsupportedSecureTransport {
            operation: "order send",
        })
    }

    pub async fn send_order_exact(&self, req: OrderSendExactRequest) -> Result<Value> {
        self.send_order_exact_with_idempotency_key(req, None).await
    }

    pub async fn send_order_exact_with_idempotency_key(
        &self,
        _req: OrderSendExactRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        Err(Rtx5Error::UnsupportedSecureTransport {
            operation: "order send",
        })
    }

    pub async fn close_order(&self, req: OrderCloseRequest) -> Result<Value> {
        self.close_order_with_idempotency_key(req, None).await
    }

    /// Compatibility overload retained for source stability.
    ///
    /// Order close is locally unsupported until the manager API provides a secure
    /// POST contract. This method returns `UnsupportedSecureTransport` without
    /// sending the request or the supplied key.
    pub async fn close_order_with_idempotency_key(
        &self,
        _req: OrderCloseRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        Err(Rtx5Error::UnsupportedSecureTransport {
            operation: "order close",
        })
    }

    pub async fn close_order_exact(&self, req: OrderCloseExactRequest) -> Result<Value> {
        self.close_order_exact_with_idempotency_key(req, None).await
    }

    pub async fn close_order_exact_with_idempotency_key(
        &self,
        _req: OrderCloseExactRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        Err(Rtx5Error::UnsupportedSecureTransport {
            operation: "order close",
        })
    }

    pub async fn modify_order(&self, req: OrderModifyRequest) -> Result<Value> {
        self.modify_order_with_idempotency_key(req, None).await
    }

    /// Compatibility overload retained for source stability.
    ///
    /// Order modification is locally unsupported until the manager API provides
    /// a secure POST contract. This method returns `UnsupportedSecureTransport`
    /// without sending the request or the supplied key.
    pub async fn modify_order_with_idempotency_key(
        &self,
        _req: OrderModifyRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        Err(Rtx5Error::UnsupportedSecureTransport {
            operation: "order modify",
        })
    }

    pub async fn modify_order_exact(&self, req: OrderModifyExactRequest) -> Result<Value> {
        self.modify_order_exact_with_idempotency_key(req, None)
            .await
    }

    pub async fn modify_order_exact_with_idempotency_key(
        &self,
        _req: OrderModifyExactRequest,
        _idempotency_key: Option<String>,
    ) -> Result<Value> {
        Err(Rtx5Error::UnsupportedSecureTransport {
            operation: "order modify",
        })
    }

    pub async fn positions(&self, login: i64) -> Result<Vec<Position>> {
        validate_positive_login(login)?;
        decode(
            self.client
                .get_with_session("/Positions", vec![("login", login.to_string())])
                .await?,
            "Vec<Position>",
        )
    }

    /// Returns the open-position `clientOrder` shape from the authoritative
    /// `/OpenedOrders?logins[]=...` contract. Pending `/Orders` uses a different
    /// response model and is intentionally not exposed by this typed method.
    pub async fn orders(&self, login: i64) -> Result<Vec<Order>> {
        validate_positive_login(login)?;
        decode(
            self.client
                .get_with_session("/OpenedOrders", vec![("logins[]", login.to_string())])
                .await?,
            "Vec<Order>",
        )
    }

    pub async fn positions_all(&self) -> Result<Vec<Position>> {
        self.positions_all_paginated(Pagination::default()).await
    }

    pub async fn positions_all_paginated(&self, pagination: Pagination) -> Result<Vec<Position>> {
        let query = pagination_query(pagination)?;
        decode(
            self.client.get_with_session("/PositionsAll", query).await?,
            "Vec<Position>",
        )
    }

    pub async fn deal_request_by_logins(
        &self,
        request: DealRequestByLoginsRequest,
    ) -> Result<Vec<Deal>> {
        validate_deal_request(&request)?;
        let mut query = request
            .logins
            .into_iter()
            .map(|login| ("logins[]", login.to_string()))
            .collect::<Vec<_>>();
        query.push(("from", request.from));
        query.push(("to", request.to));
        push_optional(&mut query, "limit", request.limit);
        push_optional(&mut query, "offset", request.offset);
        decode(
            self.client
                .get_with_session("/DealRequestByLogins", query)
                .await?,
            "Vec<Deal>",
        )
    }
}

impl FinanceApi {
    pub async fn deposit(
        &self,
        login: i64,
        amount: f64,
        comment: Option<String>,
    ) -> Result<IdempotentResponse> {
        self.deposit_with_idempotency_key(login, amount, comment, None)
            .await
    }

    /// Same as [`deposit`](Self::deposit) but lets the caller supply a stable
    /// `Idempotency-Key`.
    ///
    /// Thread one stable key and an identical payload across caller-level retries
    /// of the same logical deposit. The secure finance contract carries the key
    /// in both the JSON body and `Idempotency-Key` header; `None` generates one
    /// stable key for this logical call and its single controlled auth replay.
    pub async fn deposit_with_idempotency_key(
        &self,
        login: i64,
        amount: f64,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<IdempotentResponse> {
        let amount = require_positive_amount("amount", amount)?;
        self.secure_finance(
            "/api/v1/manager/transactions/deposit",
            login,
            &format_amount(amount),
            comment,
            idempotency_key,
            false,
        )
        .await
    }

    pub async fn deposit_exact(
        &self,
        login: i64,
        amount: DecimalValue,
        comment: Option<String>,
    ) -> Result<IdempotentResponse> {
        self.deposit_exact_with_idempotency_key(login, amount, comment, None)
            .await
    }

    pub async fn deposit_exact_with_idempotency_key(
        &self,
        login: i64,
        amount: DecimalValue,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<IdempotentResponse> {
        validate_finance_decimal(amount)?;
        self.secure_finance(
            "/api/v1/manager/transactions/deposit",
            login,
            &amount.to_string(),
            comment,
            idempotency_key,
            false,
        )
        .await
    }

    pub async fn adjust_balance(
        &self,
        req: BalanceAdjustmentRequest,
    ) -> Result<IdempotentResponse> {
        self.adjust_balance_with_idempotency_key(req, None).await
    }

    /// Same as [`adjust_balance`](Self::adjust_balance) but lets the caller supply a
    /// stable `Idempotency-Key`. Reuse it only with an identical payload for the
    /// same logical mutation; the key is sent in the JSON body and header. See
    /// [`deposit_with_idempotency_key`](Self::deposit_with_idempotency_key).
    pub async fn adjust_balance_with_idempotency_key(
        &self,
        req: BalanceAdjustmentRequest,
        idempotency_key: Option<String>,
    ) -> Result<IdempotentResponse> {
        let amount = require_positive_amount("amount", req.amount)?;
        let (path, is_credit) = finance_action(req.action)?;
        self.secure_finance(
            path,
            req.login,
            &format_amount(amount),
            req.comment,
            idempotency_key,
            is_credit,
        )
        .await
    }

    pub async fn adjust_balance_exact(
        &self,
        req: BalanceAdjustmentExactRequest,
    ) -> Result<IdempotentResponse> {
        self.adjust_balance_exact_with_idempotency_key(req, None)
            .await
    }

    pub async fn adjust_balance_exact_with_idempotency_key(
        &self,
        req: BalanceAdjustmentExactRequest,
        idempotency_key: Option<String>,
    ) -> Result<IdempotentResponse> {
        validate_finance_decimal(req.amount)?;
        let (path, is_credit) = finance_action(req.action)?;
        self.secure_finance(
            path,
            req.login,
            &req.amount.to_string(),
            req.comment,
            idempotency_key,
            is_credit,
        )
        .await
    }

    pub async fn withdraw(
        &self,
        login: i64,
        amount: f64,
        comment: Option<String>,
    ) -> Result<IdempotentResponse> {
        self.adjust_balance(BalanceAdjustmentRequest {
            login,
            amount,
            action: BalanceAction::Withdraw,
            comment,
        })
        .await
    }

    /// Same as [`withdraw`](Self::withdraw) but lets the caller supply a stable
    /// `Idempotency-Key`. Reuse it only with an identical payload for the same
    /// logical mutation; the key is sent in the JSON body and header.
    pub async fn withdraw_with_idempotency_key(
        &self,
        login: i64,
        amount: f64,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<IdempotentResponse> {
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
    ) -> Result<IdempotentResponse> {
        self.withdraw_exact_with_idempotency_key(login, amount, comment, None)
            .await
    }

    pub async fn withdraw_exact_with_idempotency_key(
        &self,
        login: i64,
        amount: DecimalValue,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<IdempotentResponse> {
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

    pub async fn transfer_exact(
        &self,
        from_login: i64,
        to_login: i64,
        amount: DecimalValue,
        comment: Option<String>,
    ) -> Result<IdempotentResponse> {
        self.transfer_exact_with_idempotency_key(from_login, to_login, amount, comment, None)
            .await
    }

    pub async fn transfer_exact_with_idempotency_key(
        &self,
        from_login: i64,
        to_login: i64,
        amount: DecimalValue,
        comment: Option<String>,
        idempotency_key: Option<String>,
    ) -> Result<IdempotentResponse> {
        validate_finance_decimal(amount)?;
        validate_finance_comment(comment.as_deref())?;
        let key = normalize_idempotency_key(idempotency_key)?;
        let body = json!({
            "from_login": from_login,
            "to_login": to_login,
            "amount": decimal_json_number(&amount.to_string())?,
            "comment": comment.unwrap_or_default(),
            "idempotency_key": key,
        });
        self.client
            .post_json_with_session_idempotent(
                "/api/v1/manager/transactions/transfer",
                Vec::new(),
                body,
                Some(key),
            )
            .await
    }

    async fn secure_finance(
        &self,
        path: &str,
        login: i64,
        amount: &str,
        comment: Option<String>,
        idempotency_key: Option<String>,
        is_credit: bool,
    ) -> Result<IdempotentResponse> {
        validate_finance_comment(comment.as_deref())?;
        validate_finance_decimal(amount.parse()?)?;
        let key = normalize_idempotency_key(idempotency_key)?;
        let body = json!({
            "login": login,
            "amount": decimal_json_number(amount)?,
            "comment": comment.unwrap_or_default(),
            "idempotency_key": key,
            "is_credit": is_credit,
        });
        self.client
            .post_json_with_session_idempotent(path, Vec::new(), body, Some(key))
            .await
    }
}

impl ReportsApi {
    pub async fn deal_history(&self, req: LoginTimeRangeRequest) -> Result<Vec<Deal>> {
        validate_positive_login(req.login)?;
        decode(
            self.client
                .get_with_session(
                    "/DealHistory",
                    vec![
                        ("login", req.login.to_string()),
                        ("from", req.from),
                        ("to", req.to),
                    ],
                )
                .await?,
            "Vec<Deal>",
        )
    }

    pub async fn daily_for_login(&self, req: LoginTimeRangeRequest) -> Result<Vec<DailyReport>> {
        validate_positive_login(req.login)?;
        decode(
            self.client
                .get_with_session(
                    "/DailyRequest",
                    vec![
                        ("login", req.login.to_string()),
                        ("from", req.from),
                        ("to", req.to),
                    ],
                )
                .await?,
            "Vec<DailyReport>",
        )
    }

    pub async fn daily_for_group(&self, req: GroupTimeRangeRequest) -> Result<Vec<DailyReport>> {
        decode(
            self.client
                .get_with_session(
                    "/DailyRequestByGroup",
                    vec![("group", req.group), ("from", req.from), ("to", req.to)],
                )
                .await?,
            "Vec<DailyReport>",
        )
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

fn decode<T: DeserializeOwned>(value: Value, model: &'static str) -> Result<T> {
    serde_json::from_value(value).map_err(|source| Rtx5Error::ResponseSchema { model, source })
}

fn validate_positive_login(login: i64) -> Result<()> {
    if login <= 0 {
        return Err(Rtx5Error::InvalidInput("login must be positive".into()));
    }
    Ok(())
}

fn validate_unique_logins(logins: &[i64], maximum: Option<usize>) -> Result<()> {
    if logins.is_empty() {
        return Err(Rtx5Error::InvalidInput(
            "at least one login is required".into(),
        ));
    }
    if maximum.is_some_and(|maximum| logins.len() > maximum) {
        return Err(Rtx5Error::InvalidInput(format!(
            "at most {} logins are allowed",
            maximum.unwrap_or_default()
        )));
    }
    let mut seen = HashSet::with_capacity(logins.len());
    for &login in logins {
        validate_positive_login(login)?;
        if !seen.insert(login) {
            return Err(Rtx5Error::InvalidInput(format!("duplicate login: {login}")));
        }
    }
    Ok(())
}

fn validate_restriction(request: &AccountRestrictionSetRequest) -> Result<()> {
    validate_positive_login(request.login)?;
    validate_decimal_bound("max_lot", request.max_lot, 1_000_000)?;
    validate_decimal_bound("max_total_lot", request.max_total_lot, 1_000_000)?;
    validate_decimal_bound("spread_markup", request.spread_markup, 100_000)?;
    if request
        .custom_leverage
        .is_some_and(|value| value == 0 || value > 10_000)
    {
        return Err(Rtx5Error::InvalidInput(
            "custom_leverage must be between 1 and 10000".into(),
        ));
    }
    if request
        .execution_delay_ms
        .is_some_and(|value| value > 60_000)
    {
        return Err(Rtx5Error::InvalidInput(
            "execution_delay_ms must be between 0 and 60000".into(),
        ));
    }
    Ok(())
}

fn validate_decimal_bound(field: &str, value: Option<DecimalValue>, maximum: i64) -> Result<()> {
    if let Some(value) = value {
        let decimal = value.as_decimal();
        if decimal.is_sign_negative() || decimal > &rust_decimal::Decimal::from(maximum) {
            return Err(Rtx5Error::InvalidInput(format!(
                "{field} must be between 0 and {maximum}"
            )));
        }
    }
    Ok(())
}

fn validate_deal_request(request: &DealRequestByLoginsRequest) -> Result<()> {
    validate_unique_logins(&request.logins, Some(100))?;
    pagination_query(Pagination {
        limit: request.limit,
        offset: request.offset,
    })?;
    let from = parse_flexible_time(&request.from)?;
    let to = parse_flexible_time(&request.to)?;
    let range = to.signed_duration_since(from);
    if range <= chrono::Duration::zero() || range > chrono::Duration::days(366) {
        return Err(Rtx5Error::InvalidInput(
            "deal history range must be positive and no longer than 366 days".into(),
        ));
    }
    Ok(())
}

fn parse_flexible_time(value: &str) -> Result<chrono::DateTime<chrono::Utc>> {
    if let Ok(value) = chrono::DateTime::parse_from_rfc3339(value) {
        return Ok(value.with_timezone(&chrono::Utc));
    }
    if let Ok(value) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S") {
        return Ok(value.and_utc());
    }
    if let Ok(value) = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        return Ok(value
            .and_hms_opt(0, 0, 0)
            .expect("midnight is a valid time")
            .and_utc());
    }
    Err(Rtx5Error::InvalidInput(format!(
        "invalid ISO time: {value}"
    )))
}

fn pagination_query(pagination: Pagination) -> Result<Vec<(&'static str, String)>> {
    if pagination
        .limit
        .is_some_and(|limit| limit == 0 || limit > 1000)
    {
        return Err(Rtx5Error::InvalidInput(
            "limit must be between 1 and 1000".into(),
        ));
    }
    let mut query = Vec::new();
    push_optional(&mut query, "limit", pagination.limit);
    push_optional(&mut query, "offset", pagination.offset);
    Ok(query)
}

fn push_optional<T: ToString>(
    query: &mut Vec<(&'static str, String)>,
    key: &'static str,
    value: Option<T>,
) {
    if let Some(value) = value {
        query.push((key, value.to_string()));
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

fn account_body(fields: Vec<(&'static str, String)>) -> Result<Value> {
    let mut body = serde_json::Map::new();
    for (key, value) in fields {
        let value = match key {
            "Leverage" => Value::Number(
                value
                    .parse()
                    .map_err(|_| Rtx5Error::InvalidInput("Leverage must be an integer".into()))?,
            ),
            "Credit" | "MarginCallLevel" | "StopOutLevel" | "CommissionRate" => {
                decimal_json_number(&value)?
            }
            "SwapFree" | "NegativeBalanceProtection" => Value::Bool(value == "true"),
            _ => Value::String(value),
        };
        body.insert(key.to_owned(), value);
    }
    Ok(Value::Object(body))
}

fn decimal_json_number(value: &str) -> Result<Value> {
    let parsed: Value = serde_json::from_str(value)
        .map_err(|_| Rtx5Error::InvalidInput("invalid decimal JSON number".into()))?;
    if !parsed.is_number() {
        return Err(Rtx5Error::InvalidInput(
            "invalid decimal JSON number".into(),
        ));
    }
    Ok(parsed)
}

fn validate_finance_decimal(value: DecimalValue) -> Result<()> {
    require_positive_decimal("amount", value)?;
    if value.as_decimal().scale() > 8
        || *value.as_decimal() > rust_decimal::Decimal::from(1_000_000_u64)
    {
        return Err(Rtx5Error::InvalidInput(
            "amount must be at most 1000000 with no more than 8 decimal places".into(),
        ));
    }
    Ok(())
}

fn validate_finance_comment(comment: Option<&str>) -> Result<()> {
    if comment.is_some_and(|value| value.len() > 512) {
        return Err(Rtx5Error::InvalidInput(
            "comment must not exceed 512 bytes".into(),
        ));
    }
    Ok(())
}

fn finance_action(action: BalanceAction) -> Result<(&'static str, bool)> {
    match action {
        BalanceAction::Deposit => Ok(("/api/v1/manager/transactions/deposit", false)),
        BalanceAction::Withdraw => Ok(("/api/v1/manager/transactions/withdraw", false)),
        BalanceAction::Credit => Ok(("/api/v1/manager/transactions/credit", true)),
        BalanceAction::Correction | BalanceAction::Bonus => {
            Err(Rtx5Error::UnsupportedSecureTransport {
                operation: "balance correction or bonus",
            })
        }
    }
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

    // Secure finance mutations accept a stable Idempotency-Key and validate it
    // before network I/O. Account creation keeps its legacy key overload only for
    // source compatibility (the key is ignored), while order mutations fail
    // locally until the manager API exposes a secure POST contract.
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
    #[cfg(feature = "insecure-legacy-connect")]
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
            Rtx5Error::UnsupportedSecureTransport { .. }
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
    async fn account_create_legacy_idempotency_argument_has_no_deduplication_claim() {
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
        assert!(matches!(err, Rtx5Error::NotConnected), "got {err:?}");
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
            let header_end = request
                .windows(4)
                .position(|window| window == b"\r\n\r\n")
                .map(|position| position + 4)
                .unwrap();
            let headers = String::from_utf8_lossy(&request[..header_end]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            while request.len() < header_end + content_length {
                let count = stream.read(&mut buffer).unwrap();
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..count]);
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

    fn response_server(
        status: &'static str,
        content_type: &'static str,
        body: &'static str,
    ) -> (String, thread::JoinHandle<String>) {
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
                let Some(header_end) = request
                    .windows(4)
                    .position(|window| window == b"\r\n\r\n")
                    .map(|position| position + 4)
                else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let content_length = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length: ")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if request.len() >= header_end + content_length {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8(request).unwrap()
        });
        (format!("http://{address}"), handle)
    }

    async fn session_client(base_url: String) -> Rtx5Client {
        let client = Rtx5Client::new(base_url).unwrap();
        client
            .save_session(Session {
                token: "access-token|refresh-token".into(),
                broker_id: None,
                raw: json!({}),
            })
            .await;
        client
    }

    #[tokio::test]
    async fn password_change_posts_secret_body_for_both_kinds_without_url_leakage() {
        for (kind, wire) in [
            (PasswordKind::Master, "USER_PASS_MAIN"),
            (PasswordKind::Investor, "USER_PASS_INVESTOR"),
        ] {
            let (base, server) = response_server("200 OK", "text/plain", "OK");
            let client = session_client(base).await;
            let secret = format!("sentinel-{wire}");
            let request = PasswordChangeRequest {
                login: 42,
                password: SecretString::new(&secret),
                kind,
            };
            assert!(!format!("{request:?}").contains(&secret));
            assert_eq!(
                client.users().password_change(request).await.unwrap(),
                PasswordChangeResult
            );
            let captured = server.join().unwrap();
            let request_line = captured.lines().next().unwrap();
            assert_eq!(request_line, "POST /UserPasswordChange HTTP/1.1");
            assert!(captured.contains("authorization: Bearer access-token"));
            assert!(!captured.contains("refresh-token"));
            assert!(captured.contains(&format!(r#""type":"{wire}""#)));
            assert!(captured.contains(&format!(r#""password":"{secret}""#)));
        }
    }

    #[tokio::test]
    async fn restriction_methods_use_proven_get_contracts() {
        let (base, server) = response_server(
            "200 OK",
            "application/json",
            r#"{"login":42,"updated":true}"#,
        );
        let client = session_client(base).await;
        let result = client
            .account_controls()
            .restrict_set(AccountRestrictionSetRequest {
                login: 42,
                no_trading: true,
                max_lot: Some("1000000".parse().unwrap()),
                spread_markup: Some("100000".parse().unwrap()),
                custom_leverage: Some(10_000),
                execution_delay_ms: Some(60_000),
                comment: Some("risk review".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(result.updated, Some(true));
        let captured = server.join().unwrap();
        let line = captured.lines().next().unwrap();
        assert!(line.starts_with("GET /AccountRestrictSet?"));
        for expected in [
            "login=42",
            "no_trading=true",
            "max_lot=1000000",
            "spread_markup=100000",
            "custom_leverage=10000",
            "execution_delay_ms=60000",
            "comment=risk+review",
        ] {
            assert!(line.contains(expected), "missing {expected} in {line}");
        }

        let invalid = AccountRestrictionSetRequest {
            login: 42,
            max_lot: Some("1000000.0001".parse().unwrap()),
            ..Default::default()
        };
        assert!(matches!(
            offline_client()
                .account_controls()
                .restrict_set(invalid)
                .await,
            Err(Rtx5Error::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn batch_reads_repeat_login_keys_and_apply_pagination() {
        let (base, server) = response_server("200 OK", "application/json", "[]");
        let client = session_client(base).await;
        assert!(
            client
                .accounts()
                .details_many(vec![7, 9])
                .await
                .unwrap()
                .is_empty()
        );
        let captured = server.join().unwrap();
        let line = captured.lines().next().unwrap();
        assert!(line.starts_with("GET /AccountDetailsMany?"));
        assert!(line.contains("login%5B%5D=7"));
        assert!(line.contains("login%5B%5D=9"));

        let (base, server) = response_server("200 OK", "application/json", "[]");
        let client = session_client(base).await;
        assert!(
            client
                .trading()
                .positions_all_paginated(Pagination {
                    limit: Some(25),
                    offset: Some(50),
                })
                .await
                .unwrap()
                .is_empty()
        );
        let captured = server.join().unwrap();
        let line = captured.lines().next().unwrap();
        assert!(line.contains("/PositionsAll?limit=25&offset=50"));
        assert!(!line.contains("login"));

        let (base, server) = response_server("200 OK", "application/json", "[]");
        let client = session_client(base).await;
        client
            .trading()
            .deal_request_by_logins(DealRequestByLoginsRequest {
                logins: vec![7, 9],
                from: "2026-01-01".into(),
                to: "2026-12-31T23:59:59Z".into(),
                limit: Some(100),
                offset: Some(0),
            })
            .await
            .unwrap();
        let captured = server.join().unwrap();
        let line = captured.lines().next().unwrap();
        assert!(line.contains("logins%5B%5D=7"));
        assert!(line.contains("logins%5B%5D=9"));
        assert!(line.contains("limit=100&offset=0"));
    }

    #[tokio::test]
    async fn orders_uses_opened_orders_wire_contract_and_typed_response() {
        let (base, server) = response_server(
            "200 OK",
            "application/json",
            r#"[{"ticket":991,"login":42,"symbol":"EURUSD","side":"BUY","volume":10000,"lots":0.1,"openPrice":1.10125,"closePrice":1.1025,"openTime":1770000000,"closeTime":0,"profit":12.5,"swap":-0.25,"commission":-0.75,"state":"PLACED","futureField":null}]"#,
        );
        let client = session_client(base).await;
        let orders = client.trading().orders(42).await.unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].ticket, 991);
        assert_eq!(orders[0].open_price.to_string(), "1.10125");
        assert_eq!(orders[0].state, "PLACED");

        let captured = server.join().unwrap();
        let line = captured.lines().next().unwrap();
        assert_eq!(line, "GET /OpenedOrders?logins%5B%5D=42 HTTP/1.1");
        assert!(!line.contains("/Orders?"));
        assert!(captured.contains("authorization: Bearer access-token"));
        assert!(!captured.contains("refresh-token"));
    }

    #[tokio::test]
    async fn orders_preserves_typed_not_found_error_without_body_leakage() {
        let (base, server) = response_server(
            "404 Not Found",
            "application/json",
            r#"{"message":"Account 42 not found","code":"MT_RET_ERR_NOTFOUND","stackTrace":null}"#,
        );
        let client = session_client(base).await;
        let error = client.trading().orders(42).await.unwrap_err();
        let captured = server.join().unwrap();
        assert_eq!(
            captured.lines().next().unwrap(),
            "GET /OpenedOrders?logins%5B%5D=42 HTTP/1.1"
        );
        assert_eq!(error.parsed_api_body().unwrap().code, "MT_RET_ERR_NOTFOUND");
        assert!(!error.to_string().contains("Account 42"));
        assert!(!format!("{error:?}").contains("Account 42"));
    }

    #[test]
    fn batch_validation_rejects_boundaries_before_network_io() {
        for logins in [vec![], vec![0], vec![1, 1]] {
            assert!(validate_unique_logins(&logins, Some(100)).is_err());
        }
        assert!(validate_unique_logins(&(1..=100).collect::<Vec<_>>(), Some(100)).is_ok());
        assert!(validate_unique_logins(&(1..=101).collect::<Vec<_>>(), Some(100)).is_err());
        let request = |from: &str, to: &str| DealRequestByLoginsRequest {
            logins: vec![1],
            from: from.into(),
            to: to.into(),
            limit: None,
            offset: None,
        };
        assert!(validate_deal_request(&request("2026-01-01", "2026-01-01")).is_err());
        assert!(validate_deal_request(&request("2025-01-01", "2026-01-03")).is_err());
        assert!(validate_deal_request(&request("2025-01-01", "2026-01-02")).is_ok());
        assert!(
            pagination_query(Pagination {
                limit: Some(0),
                offset: None
            })
            .is_err()
        );
    }

    #[tokio::test]
    async fn api_errors_remain_redacted_and_have_typed_accessor() {
        let (base, server) = response_server(
            "403 Forbidden",
            "application/json",
            r#"{"message":"denied","code":"MT_RET_ERR_PERMISSIONS","stackTrace":null}"#,
        );
        let client = session_client(base).await;
        let error = client
            .account_controls()
            .restrict_get(42)
            .await
            .unwrap_err();
        server.join().unwrap();
        assert!(!error.to_string().contains("denied"));
        assert!(!format!("{error:?}").contains("denied"));
        let parsed = error.parsed_api_body().unwrap();
        assert_eq!(parsed.code, "MT_RET_ERR_PERMISSIONS");
        assert_eq!(parsed.stack_trace, None);
    }

    #[tokio::test]
    async fn exact_order_fails_locally_without_secure_manager_transport() {
        let client = offline_client();
        let error = client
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
            .unwrap_err();
        assert!(matches!(
            error,
            Rtx5Error::UnsupportedSecureTransport {
                operation: "order send"
            }
        ));
    }

    #[tokio::test]
    async fn account_create_posts_legacy_fields_in_json_only() {
        let (base_url, server) = one_request_server();
        let client = Rtx5Client::new(base_url).unwrap();
        client
            .save_session(Session {
                token: "access-token".into(),
                broker_id: None,
                raw: json!({"access_token":"access-token", "refresh_token":"refresh-token"}),
            })
            .await;
        client
            .accounts()
            .create_trading_account_exact(CreateAccountExactRequest {
                master_password: "master-secret".into(),
                investor_password: Some("investor-secret".into()),
                group: "demo/STD".into(),
                leverage: Some(100),
                credit: Some("12.34000001".parse().unwrap()),
                email: Some("trader@example.com".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /AccountCreate HTTP/1.1"));
        assert!(!request.starts_with("POST /AccountCreate?"));
        assert!(request.contains(r#""master_pass":"master-secret""#));
        assert!(request.contains(r#""investor_pass":"investor-secret""#));
        assert!(request.contains(r#""Leverage":100"#));
        assert!(request.contains(r#""Credit":12.34000001"#));
        assert!(request.contains("authorization: Bearer access-token"));
        assert!(!request.contains("refresh-token"));
    }

    #[tokio::test]
    async fn finance_posts_exact_body_key_and_no_query() {
        let (base_url, server) = one_request_server();
        let client = Rtx5Client::new(base_url).unwrap();
        client
            .save_session(Session {
                token: "access-token".into(),
                broker_id: None,
                raw: json!({"access_token":"access-token", "refresh_token":"refresh-token"}),
            })
            .await;
        client
            .finance()
            .deposit_exact_with_idempotency_key(
                42,
                "123.45670001".parse().unwrap(),
                Some("safe comment".into()),
                Some("stable-key-123".into()),
            )
            .await
            .unwrap();
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /api/v1/manager/transactions/deposit HTTP/1.1"));
        assert!(!request.starts_with("POST /api/v1/manager/transactions/deposit?"));
        assert!(request.contains(r#""login":42"#));
        assert!(request.contains(r#""amount":123.45670001"#));
        assert!(request.contains(r#""idempotency_key":"stable-key-123""#));
        assert!(request.contains("idempotency-key: stable-key-123"));
        assert!(!request.contains("refresh-token"));
    }
}
