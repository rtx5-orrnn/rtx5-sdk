# API Coverage

SDK v1 wraps the stable CRM-critical RTX5 manager operations.

| SDK method | RTX5 endpoint |
|---|---|
| `client.connect()` / `auth().login_v2(...)` | `POST /api/v2/auth/login` (secure default) |
| `auth().connect_manager_legacy(...)` *(deprecated)* | `GET /Connect` |
| `accounts().create_trading_account(...)` | `GET /AccountCreate` |
| `accounts().create_and_deposit(...)` | `GET /AccountCreateAndDeposit` |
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
| `trading().close_order(...)` | `GET /OrderClose` |
| `trading().modify_order(...)` | `GET /OrderModify` |
| `finance().deposit(...)` | `GET /Deposit` |
| `finance().adjust_balance(...)` | `GET /BalanceAdjustment` |
| `reports().deal_history(...)` | `GET /DealHistory` |
| `reports().daily_for_login(...)` | `GET /DailyRequest` |
| `reports().daily_for_group(...)` | `GET /DailyRequestByGroup` |
| `raw().get(...)` | Any manager GET endpoint with session token |
| `raw().post_json(...)` | Any manager POST endpoint with session token |

## Future Typed Modules

The following modules should be expanded after the first broker CRM integration:

- risk limits and exposure
- IB/referral
- prop-firm challenge accounts
- bonus and contest modules
- copy trading
- PAMM/MAM
- payment request approval
- routing and LP administration
- webhooks
