# Technical architecture

## Overview

`rtx5-sdk` is a Rust library crate, not a standalone backend service. Its public entry point is `src/lib.rs`, which exports `Rtx5Client`, error types, request types, and module-specific API wrappers. The architecture is a thin asynchronous HTTP client over RTX5 manager-style endpoints. It builds URLs, sends HTTP requests with `reqwest`, stores a manager session token in memory, and returns untyped `serde_json::Value` responses because the upstream RTX5 responses are mixed legacy and JSON shapes. Evidence: `Cargo.toml`, `src/lib.rs`, `src/client.rs`, `src/modules.rs`, `README.md`.

## Components / services

| Component | Responsibility | Evidence |
|---|---|---|
| `Rtx5Client` | Owns HTTP client, prefix-preserving base URL, manager config, broker scope, zeroizing stored session, reauthentication lock, retry policy, and response cap. | `src/client.rs` |
| `Rtx5ClientBuilder` | Builds clients from base URL, broker ID, manager login/password, server, optional custom HTTP client, `RetryPolicy`, and `max_response_bytes`. | `src/client.rs` |
| `AuthApi` | Connects to `/Connect` and `/api/v2/auth/login`, extracts session token, and saves session. | `src/modules.rs` |
| `AccountsApi` | Creates accounts, create-and-deposit flows, account listing, and account details. | `src/modules.rs` |
| `GroupsApi` | Lists, reads, creates, updates, and deletes groups. | `src/modules.rs` |
| `SymbolsApi` | Lists symbols by group, lists all symbol names, and fetches a symbol. | `src/modules.rs` |
| `MarketDataApi` | Reads last ticks, candles, and tick history. | `src/modules.rs` |
| `TradingApi` | Sends, closes, modifies orders, and reads positions/orders. | `src/modules.rs` |
| `FinanceApi` | Deposits, withdraws, and performs balance adjustments. | `src/modules.rs` |
| `ReportsApi` | Reads deal history and daily reports. | `src/modules.rs` |
| `RawApi` | Provides fallback GET and JSON POST calls for endpoints not yet wrapped. | `src/modules.rs` |
| Example binaries | Demonstrate connection, account creation, finance, and market-data calls. | `examples/*.rs` |
| Existing documentation | Describes CRM integration, API coverage, security rules, and rollout plan. | `docs/*.md` |
| Postman collection | Provides smoke tests for selected manager endpoints. | `postman/RTX5-SDK.postman_collection.json` |

## Technology stack

| Area | Technology | Evidence |
|---|---|---|
| Language | Rust, edition 2024 | `Cargo.toml` |
| Package type | Rust library crate | `Cargo.toml`, `src/lib.rs` |
| HTTP client | `reqwest` 0.12 with JSON and `rustls-tls` features | `Cargo.toml`, `Cargo.lock` |
| Async runtime primitives | `tokio` sync primitives in the library; examples use `tokio` macros and multi-thread runtime | `Cargo.toml`, `src/client.rs`, `examples/*.rs` |
| Serialization | `serde`, `serde_json` | `Cargo.toml`, `src/types.rs`, `src/client.rs` |
| Exact base-10 values | `rust_decimal` exposed through `DecimalValue` | `Cargo.toml`, `src/types.rs` |
| Error handling | `thiserror` | `Cargo.toml`, `src/error.rs` |
| URL handling | `url` | `Cargo.toml`, `src/client.rs` |
| Secret memory hygiene | `zeroize` for SDK-owned storage and explicit clearing of public secret-bearing values | `Cargo.toml`, `src/client.rs`, `src/types.rs` |
| CI | GitHub Actions running `cargo fmt --check` and `cargo test --all` | `.github/workflows/ci.yml` |
| Database | Not found in codebase |
| Cache | Not found in codebase |
| Queue or background worker | Not found in codebase |
| Web framework / HTTP server | Not found in codebase |

## Data model

This repo does not define persistent database entities, migrations, ORM models, or schema files. The data model is a set of SDK request/response structures and an in-memory session.

| Model | Key fields | Purpose | Evidence |
|---|---|---|---|
| `Session` | `token`, `broker_id`, `raw`; `access_token()` and optional `refresh_token()` accessors | Public auth result with redacted `Debug` and explicit `Zeroize`; internal storage keeps private zeroizing copies. | `src/client.rs` |
| `RetryPolicy` | `max_retries`, `base_delay`, `max_delay` | Configures bounded retry behavior for classified safe reads. | `src/client.rs` |
| `DecimalValue` | exact `rust_decimal::Decimal` | String-parsed/string-serialized base-10 request value that never converts through `f64`. | `src/types.rs` |
| `ManagerLoginRequest` | `user`, `password`, `server`, `broker_id` | Authenticates a manager session. | `src/types.rs` |
| `CreateAccountRequest` | `master_password`, `group`, optional identity/profile/account fields | Builds account creation query parameters for `/AccountCreate`. | `src/types.rs`, `src/modules.rs` |
| `CreateAccountAndDepositRequest` | `account`, `amount` | Creates an account and deposits an initial amount. | `src/types.rs`, `src/modules.rs` |
| `OrderSendRequest` | `login`, `symbol`, `operation`, `lots`, optional price/SL/TP | Sends a trade order. | `src/types.rs`, `src/modules.rs` |
| `OrderCloseRequest` | `login`, `ticket`, optional `lots` | Closes an order. | `src/types.rs`, `src/modules.rs` |
| `OrderModifyRequest` | `login`, `ticket`, optional price/SL/TP | Modifies an order. | `src/types.rs`, `src/modules.rs` |
| `BalanceAdjustmentRequest` | `login`, `amount`, `action`, optional `comment` | Performs deposit, withdrawal, credit, correction, or bonus balance changes. | `src/types.rs`, `src/modules.rs` |
| Exact request types | `CreateAccountExactRequest`, `CreateAccountAndDepositExactRequest`, `OrderSendExactRequest`, `OrderCloseExactRequest`, `OrderModifyExactRequest`, `BalanceAdjustmentExactRequest` | Parallel exact-decimal mutation inputs. Legacy `f64` types remain compatibility conveniences. | `src/types.rs`, `src/modules.rs` |
| `TimeRangeRequest` | `from`, `to` | Supplies market-data ranges. | `src/types.rs`, `src/modules.rs` |
| `LoginTimeRangeRequest` | `login`, `from`, `to` | Supplies report ranges for an account login. | `src/types.rs`, `src/modules.rs` |
| `GroupTimeRangeRequest` | `group`, `from`, `to` | Supplies report ranges for a group. | `src/types.rs`, `src/modules.rs` |
| Persistent tables / migrations | Not found in codebase | This SDK does not own storage. | Repository tree |

## API design

The SDK is a client for external RTX5 endpoints; these are not routes served by this repo. Session-backed calls authenticate with `Authorization: Bearer` only (sending only the access half of any exact `<access>|<refresh>` token); the deprecated `?id=<token>` query transport is no longer attached. Account creation/create-and-deposit, order send/close/modify, finance mutations, and group create/update POST calls add an `Idempotency-Key` header; disconnect and group delete do not. The SDK does not assert server-side de-duplication. Legacy `f64` mutation methods format values to a bounded eight decimal places; parallel `_exact` methods emit `DecimalValue` directly. Evidence: `src/client.rs`, `src/modules.rs`.

| SDK method | HTTP method | External path | Purpose | Auth required |
|---|---:|---|---|---|
| `client.connect()` / `auth().login_v2(...)` | POST | `/api/v2/auth/login` | Connect manager session (secure default; password in body) | Manager login, password, server; optional broker ID |
| `auth().connect_manager_legacy(...)` *(deprecated)* | GET | `/Connect` | Legacy connect (password in query string) | Manager login, password, server; optional broker ID |
| `client.disconnect()` | GET | `/Disconnect` | Disconnect current session | Manager session |
| `accounts().create_trading_account(...)` | GET | `/AccountCreate` | Create trading account | Manager session |
| `accounts().create_trading_account_exact(...)` | GET | `/AccountCreate` | Create account with exact decimal fields | Manager session |
| `accounts().create_and_deposit(...)` | GET | `/AccountCreateAndDeposit` | Create account with deposit | Manager session |
| `accounts().list()` | GET | `/Accounts` | List accounts | Manager session |
| `accounts().details(login)` | GET | `/AccountDetails` | Read account details | Manager session |
| `groups().list()` | GET | `/GroupList` | List groups | Manager session |
| `groups().get(group)` | GET | `/GroupGet` | Read group | Manager session |
| `groups().create(GroupConfig)` | POST | `/GroupCreate` | Create group from validated config | Manager session |
| `groups().update(GroupConfig)` | POST | `/GroupUpdate` | Update group from validated config | Manager session |
| `groups().create_raw(body)` / `update_raw(body)` *(deprecated)* | POST | `/GroupCreate` / `/GroupUpdate` | Unvalidated raw-body escape hatch | Manager session |
| `groups().delete(group)` | GET | `/GroupDelete` | Delete group | Manager session |
| `symbols().list_for_group(group)` | GET | `/SymbolList` | List symbols for group | Manager session |
| `symbols().all_names()` | GET | `/SymbolsList` | List all symbol names | Manager session |
| `symbols().get(symbol)` | GET | `/SymbolGet` | Read symbol details | Manager session |
| `market_data().last_tick(symbols)` | GET | `/TickLast` | Read latest ticks | Manager session |
| `market_data().candles(symbol, range)` | GET | `/ChartRequest` | Read candle/chart data | Manager session |
| `market_data().tick_history(symbol, range)` | GET | `/TickHistory` | Read tick history | Manager session |
| `trading().send_order(...)` | GET | `/OrderSend` | Send order | Manager session |
| `trading().send_order_exact(...)` | GET | `/OrderSend` | Send order with exact decimal values | Manager session |
| `trading().close_order(...)` | GET | `/OrderClose` | Close order | Manager session |
| `trading().modify_order(...)` | GET | `/OrderModify` | Modify order | Manager session |
| `trading().positions(login)` | GET | `/Positions` | Read positions | Manager session |
| `trading().orders(login)` | GET | `/Orders` | Read orders | Manager session |
| `finance().deposit(...)` | GET | `/Deposit` | Deposit funds | Manager session |
| `finance().adjust_balance(...)` | GET | `/BalanceAdjustment` | Deposit, withdraw, credit, correction, or bonus | Manager session |
| `finance().adjust_balance_exact(...)` | GET | `/BalanceAdjustment` | Exact decimal balance adjustment | Manager session |
| `reports().deal_history(...)` | GET | `/DealHistory` | Read deal history | Manager session |
| `reports().daily_for_login(...)` | GET | `/DailyRequest` | Read daily report for login | Manager session |
| `reports().daily_for_group(...)` | GET | `/DailyRequestByGroup` | Read daily report for group | Manager session |
| `raw().get(...)` | GET | caller-supplied path | Call any manager GET endpoint | Manager session |
| `raw().post_json(...)` | POST | caller-supplied path | Call any manager JSON POST endpoint | Manager session |

## Key data flows

### Manager connection

1. CRM backend creates `Rtx5Client` with base URL, broker ID, manager login, manager password, and server. Evidence: `src/client.rs`.
2. CRM backend calls `client.connect().await?`. Evidence: `src/client.rs`.
3. SDK calls `AuthApi::login_v2`, validates that manager user, password, and server are non-empty, then `POST`s them as a JSON body to `/api/v2/auth/login` (the manager password is never placed in the URL). Evidence: `src/modules.rs`. The legacy `GET /Connect` path remains available via the deprecated `connect_manager_legacy`.
4. SDK extracts a token from `access_token`, `token`, `session_token`, or `id` in the response. Evidence: `src/client.rs`.
5. SDK derives a private, zeroizing `StoredSession` from the public login result and saves it in an in-memory `RwLock`; public session access returns a clone. Evidence: `src/client.rs`.
6. Classified safe reads retry bounded transient failures. Their first `401` coordinates through one reauthentication lock, securely logs in again, and replays once. No refresh-token HTTP endpoint is invoked. Evidence: `src/client.rs`, `src/modules.rs`.

### Request and response transport

1. `url_for` appends the SDK request path beneath the configured base URL path;
   it rejects paths that could escape that prefix.
2. Only source-classified reads use the default `RetryPolicy` (two retries,
   100 ms exponential base, 30 s ceiling) for connect/timeouts and statuses
   `429`, `502`, `503`, and `504`. Mutations and raw calls are single-attempt.
3. Every response body is read incrementally under an 8 MiB default cap,
   including errors and auth/retry attempts. Invalid UTF-8 and oversized bodies
   return dedicated redacted errors.
4. Accepted responses remain opaque `serde_json::Value`; typed response DTOs
   are intentionally deferred until authoritative schemas or fixtures exist.

### Account approval and creation

1. Inferred from docs: a CRM user submits an account request and a broker admin approves it. Evidence: `docs/CRM_INTEGRATION.md`.
2. CRM backend connects through `Rtx5Client`. Evidence: `examples/create_account.rs`.
3. CRM backend calls `accounts().create_trading_account(CreateAccountRequest { ... })`. Evidence: `src/modules.rs`, `examples/create_account.rs`.
4. SDK converts the request into RTX5 manager query parameters and calls `/AccountCreate`. Evidence: `src/modules.rs`.
5. CRM backend stores the returned account login. Evidence: `docs/CRM_INTEGRATION.md`.

### Finance adjustment

1. CRM backend connects through the SDK. Evidence: `examples/finance.rs`.
2. CRM backend calls `finance().deposit`, `finance().withdraw`, or `finance().adjust_balance`. Evidence: `src/modules.rs`.
3. SDK calls `/Deposit` or `/BalanceAdjustment` with login, amount, action, and optional comment. Evidence: `src/modules.rs`.
4. Existing docs recommend broker-admin approval and audit logging around finance operations. Evidence: `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`, `docs/SECURITY.md`.

## External integrations & dependencies

| Integration | How it is used | Evidence |
|---|---|---|
| RTX5 broker backend / manager APIs | All SDK modules call RTX5 manager-style HTTP endpoints under the configured base URL. | `src/client.rs`, `src/modules.rs`, `docs/API_COVERAGE.md` |
| Broker CRM backend | Intended host application that stores credentials, creates the SDK client, and exposes CRM-owned routes. | `README.md`, `docs/CRM_INTEGRATION.md` |
| Postman | Smoke-test collection for selected endpoints. | `postman/RTX5-SDK.postman_collection.json` |
| crates.io dependencies | Runtime and transitive Rust dependencies are locked in `Cargo.lock`. | `Cargo.toml`, `Cargo.lock` |

## Configuration and environment

The library itself accepts configuration through the builder. Examples and docs read the following environment variables from the consuming backend or shell. Values are intentionally omitted.

| Variable | Purpose | Evidence |
|---|---|---|
| `RTX5_BASE_URL` | Base URL for the RTX5 broker backend. | `.env.example`, `README.md`, `examples/*.rs` |
| `RTX5_BROKER_ID` | Broker tenant or scope identifier. | `.env.example`, `README.md`, `examples/*.rs` |
| `RTX5_MANAGER_LOGIN` | Manager login used by the CRM backend. | `.env.example`, `README.md`, `examples/*.rs` |
| `RTX5_MANAGER_PASSWORD` | Manager password used by the CRM backend. | `.env.example`, `README.md`, `examples/*.rs` |
| `RTX5_SERVER` | Registered RTX5 server address. | `.env.example`, `README.md`, `examples/*.rs` |
| `RTX5_DEFAULT_GROUP` | Default account group used by account creation examples and integration docs. | `.env.example`, `examples/create_account.rs`, `docs/CRM_INTEGRATION.md` |
| `RTX5_DEFAULT_CURRENCY` | Default currency described in integration docs and sample env. | `.env.example`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md` |
| `RTX5_DEFAULT_LEVERAGE` | Default leverage described in integration docs and sample env. | `.env.example`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md` |
| `RTX5_TRADER_PASSWORD` | Optional trader password used by the account creation example. | `examples/create_account.rs` |
| `RTX5_TEST_EMAIL` | Optional test email used by the account creation example. | `examples/create_account.rs` |
| `RTX5_TEST_LOGIN` | Login used by the finance example. | `examples/finance.rs` |

## Infrastructure & deployment

This repo contains GitHub Actions CI for Rust formatting and tests. It does not contain Docker, docker-compose, Terraform, Kubernetes manifests, deployment scripts, or a runtime service definition. The existing security docs state that the SDK runs inside the broker CRM backend process and does not require RTX5 backend source code. Evidence: `.github/workflows/ci.yml`, `docs/SECURITY.md`, repository tree.

## Observability

Not found in codebase for runtime observability. There is no logging implementation, metrics endpoint, tracing setup, health-check route, or telemetry exporter in this SDK. Existing docs recommend audit logging in the consuming CRM backend, but that storage and logging implementation is outside this repo. Evidence: `docs/SECURITY.md`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`.

## Security overview

The SDK authenticates to RTX5 using manager credentials and stores resulting
session material in private, best-effort zeroizing memory. Session-backed calls
attach only an `Authorization: Bearer` credential. Manual `Debug` output redacts
manager/trader passwords, sessions, auth payloads, and API response bodies.
Public secret-bearing values can be explicitly zeroized, but allocator,
serializer, HTTP-buffer, and caller-clone erasure is not guaranteed. Existing
docs require credentials/tokens to stay server-side, TLS, scoped manager
permissions, and CRM-owned audit logging. The crate does not implement CRM user
authentication, RBAC, encrypted storage, CORS, a request-rate governor, or
security headers because it is not an HTTP server. Evidence: `src/client.rs`,
`src/types.rs`, `src/error.rs`, `src/modules.rs`, `docs/SECURITY.md`.

## Explicitly deferred architecture

The crate does not implement WebSocket streaming or a guarantee that polling
recovers every tick. It does not define typed RTX5 response DTOs, a refresh-token
HTTP operation, password-change/disable/resume wrappers, or other unconfirmed
lifecycle endpoints. It also does not implement an AUJ adapter or prove any
broker is live or production-ready. Those require authoritative upstream
contracts, consuming-application code, credentials, and separate live tests.
