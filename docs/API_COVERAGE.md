# API Coverage

SDK 0.2.0 wraps the following source-verified RTX5 manager operations. This is
crate coverage, not proof that a particular broker enables each endpoint.

| SDK method | RTX5 endpoint |
|---|---|
| `client.connect()` / `auth().login_v2(...)` | `POST /api/v2/auth/login` (secure default) |
| `auth().connect_manager_legacy(...)` *(deprecated)* | `GET /Connect` |
| `accounts().create_trading_account(...)` | `GET /AccountCreate` |
| `accounts().create_trading_account_exact(...)` | `GET /AccountCreate` |
| `accounts().create_and_deposit(...)` | `GET /AccountCreateAndDeposit` |
| `accounts().create_and_deposit_exact(...)` | `GET /AccountCreateAndDeposit` |
| `accounts().list()` | `GET /Accounts` |
| `accounts().details(login)` | `GET /AccountDetails` |
| `groups().list()` | `GET /GroupList` |
| `groups().get(group)` | `GET /GroupGet` |
| `groups().create(GroupConfig)` | `POST /GroupCreate` (validated) |
| `groups().update(GroupConfig)` | `POST /GroupUpdate` (validated) |
| `groups().create_raw(body)` / `update_raw(body)` *(deprecated)* | `POST /GroupCreate` / `/GroupUpdate` |
| `groups().delete(group)` | `GET /GroupDelete` |
| `symbols().list_for_group(group)` | `GET /SymbolList` |
| `symbols().all_names()` | `GET /SymbolsList` |
| `symbols().get(symbol)` | `GET /SymbolGet` |
| `market_data().last_tick(symbols)` | `GET /TickLast` |
| `market_data().candles(symbol, range)` | `GET /ChartRequest` |
| `market_data().tick_history(symbol, range)` | `GET /TickHistory` |
| `trading().send_order(...)` | `GET /OrderSend` |
| `trading().send_order_exact(...)` | `GET /OrderSend` |
| `trading().close_order(...)` | `GET /OrderClose` |
| `trading().close_order_exact(...)` | `GET /OrderClose` |
| `trading().modify_order(...)` | `GET /OrderModify` |
| `trading().modify_order_exact(...)` | `GET /OrderModify` |
| `trading().positions(login)` | `GET /Positions` |
| `trading().orders(login)` | `GET /Orders` |
| `finance().deposit(...)` | `GET /Deposit` |
| `finance().deposit_exact(...)` | `GET /Deposit` |
| `finance().adjust_balance(...)` | `GET /BalanceAdjustment` |
| `finance().adjust_balance_exact(...)` | `GET /BalanceAdjustment` |
| `finance().withdraw(...)` | `GET /BalanceAdjustment` |
| `finance().withdraw_exact(...)` | `GET /BalanceAdjustment` |
| `reports().deal_history(...)` | `GET /DealHistory` |
| `reports().daily_for_login(...)` | `GET /DailyRequest` |
| `reports().daily_for_group(...)` | `GET /DailyRequestByGroup` |
| `raw().get(...)` | Any manager GET endpoint with session token |
| `raw().post_json(...)` | Any manager POST endpoint with session token |

Every listed mutation that has an exact counterpart also has an
`_exact_with_idempotency_key` variant; legacy keyed mutations retain their
`_with_idempotency_key` variants. Headers express request identity only. The
crate cannot guarantee server-side de-duplication.

## Automatic replay classification

Only these reads use configured transport/status retries and one-time `401`
reauthentication: account list/details; group list/get; symbol list/all/get;
last tick/candles/tick history; positions/orders; deal history; daily reports.

Login/connect, disconnect, account/group/trading/finance mutations, deprecated
raw group writes, and both `RawApi` methods are sent once. Classification is by
SDK operation, not HTTP verb, because several state changes use `GET`.

## Deferred coverage

- Responses remain `serde_json::Value`; typed RTX5 response DTOs await
  authoritative schemas or captured fixtures.
- WebSocket/streaming and every-tick recovery guarantees are not implemented.
- Password change, account disable/resume, and other lifecycle wrappers await
  confirmed endpoint contracts. `RawApi` is the caller-controlled fallback.
- Refresh tokens can be parsed from `Session::refresh_token`, but no refresh
  HTTP endpoint is implemented. Safe-read recovery uses secure re-login.
- AUJ adoption, broker availability, and production readiness are outside this
  source-only coverage table and require separate live verification.
