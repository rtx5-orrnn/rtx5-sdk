# API coverage

SDK 0.2.0 exposes the source-verified manager operations below. `implemented`
means the Rust client and contract tests exist; it is not evidence that a live
broker enables the endpoint. `blocked-contract` means the public compatibility
method fails locally with `UnsupportedSecureTransport` or no stream API ships.

## Capability matrix

| Capability | Status | Source-verified endpoint | Authentication |
|---|---|---|---|
| Secure manager login | implemented | `POST /Connect` | Manager credentials in JSON body |
| Explicit/session refresh | implemented | `POST /api/v1/manager/auth/refresh` | Refresh token in JSON body |
| Account creation | implemented | `POST /AccountCreate` | Manager bearer session |
| Account create and deposit | blocked-contract | No secure manager POST contract | No network request |
| Account details | implemented, typed | `GET /AccountDetails` | Manager bearer session |
| Batch account details | implemented, typed | `GET /AccountDetailsMany` | Manager bearer session |
| Restriction set/get/clear | implemented, typed | `GET /AccountRestrictSet`, `/AccountRestrictGet`, `/AccountRestrictClear` | Manager bearer session; server permissions apply |
| Account disable or halt/resume with read-back | blocked-contract | No independent authoritative contract | No SDK operation |
| Master password change | implemented, typed result | `POST /UserPasswordChange` with `USER_PASS_MAIN` | Manager bearer session; `manage_accounts` |
| Investor password change | implemented, typed result | `POST /UserPasswordChange` with `USER_PASS_INVESTOR` | Manager bearer session; `manage_accounts` |
| Position reads | implemented, typed | `GET /Positions` | Manager bearer session |
| All/batch position reads | implemented, typed | `GET /PositionsAll` with optional pagination | Manager bearer session |
| Opened order reads | implemented, typed | `GET /OpenedOrders` | Manager bearer session |
| Manager order send/close/modify | blocked-contract | No secure manager POST contracts | No network request |
| Deal history | implemented, typed | `GET /DealHistory` | Manager bearer session |
| Batch deal reads | implemented, typed | `GET /DealRequestByLogins` | Manager bearer session |
| Last tick | implemented, typed | `GET /TickLast` | Manager bearer session |
| Candles | implemented, typed | `GET /ChartRequest` | Manager bearer session |
| Tick history | implemented, untyped | `GET /TickHistory` | Manager bearer session |
| Daily report by login/group | implemented, typed | `GET /DailyRequest`, `/DailyRequestByGroup` | Manager bearer session |
| Deposit, withdrawal, adjustment, transfer | implemented, secure/idempotent | `POST /api/v1/manager/transactions/*` | Manager bearer session; stable key in body and header |
| Tick stream | blocked-contract | Legacy `GET /OnTick`; proposed `/manager/ws/v1` not shipped in SDK | Legacy route requires deprecated query token |
| Position stream | blocked-contract | Legacy `GET /OnPositionUpdate`; proposed `/manager/ws/v1` not shipped in SDK | Legacy route requires deprecated query token |
| Account position signal | implemented with optional `nats` feature | Core NATS `rtx5.positions.<positive-login>` | Dedicated backend NATS credentials; TLS by default |
| Deal stream | blocked-contract | Legacy `GET /OnDealUpdate`; proposed `/manager/ws/v1` not shipped in SDK | Legacy route requires deprecated query token |
| Account stream | blocked-contract | Legacy `GET /OnAccountUpdate`; proposed `/manager/ws/v1` not shipped in SDK | Legacy route requires deprecated query token |

The typed response set is `AccountDetails`, `Position`, `Order`, `Deal`, `Tick`,
`Candle`, and `DailyReport`. Restriction, mutation, permission, API-error, and
idempotency results also have public models. Group, symbol, account-list,
account-create, and tick-history responses remain `serde_json::Value` because no
authoritative typed contract was established for them.

## Other implemented operations

| SDK method | Endpoint |
|---|---|
| `groups().list()` / `get(...)` | `GET /GroupList`, `/GroupGet` |
| `groups().create(...)` / `update(...)` | `POST /GroupCreate`, `/GroupUpdate` |
| `groups().delete(...)` | `GET /GroupDelete` |
| `symbols().list_for_group(...)` / `all_names()` / `get(...)` | `GET /SymbolList`, `/SymbolsList`, `/SymbolGet` |
| `raw().get(...)` / `post_json(...)` | Caller-selected manager endpoint; explicitly non-retried |

The insecure legacy `GET /Connect` login exists only when the
`insecure-legacy-connect` feature is enabled and is deprecated. Normal
session-backed requests use only the access token as an `Authorization: Bearer`
credential; the refresh token is never put in a URL or bearer header.

## Refresh, retries, and mutation replay

Safe reads use bounded transport/status retries. After a `401`, the client runs
a single-flight refresh, atomically rotates the access/refresh pair, and replays
the read once. An explicit `auth().refresh()` uses the same operation. A failed
or unusable refresh clears the stale session; the SDK does not silently fall
back to replaying manager credentials.

`POST /AccountCreate` is sent once and has no claimed server idempotency.
Create-and-deposit and manager order mutations do zero I/O because only
credential/money-bearing GET contracts were available. Secure finance mutations
use a stable key in both the request body and `Idempotency-Key` header. A caller
may retry only the same logical operation with the identical key and payload;
this is not a universal idempotency claim for other endpoints.

## Decimal and streaming boundaries

`DecimalValue` parses decimal strings and JSON numeric tokens without routing
through an SDK `f64`. Its normal serde serialization is a decimal string; secure
finance request builders emit a validated JSON number to match their backend
contract. The SDK preserves the lexical value it receives, but cannot recover
precision already lost before serialization by an upstream Go `float64`.

The four requested WebSocket streams are not shipped. The inspected legacy
`/On*` implementation requires a deprecated `?id=<token>` upgrade credential,
while the SDK requires secrets to stay out of URLs. A proposed secure
`/manager/ws/v1` protocol and shared schemas/fixtures now document the required
replacement, but source artifacts do not prove an approved, deployed, compatible
Achiever runtime. Consequently this crate makes no gap-free, deduplication,
replay, or reconnect-authority promise.

See the [WebSocket real-time guide](../WEBSOCKET_REALTIME_GUIDE.md) for the
blocker and future AUJ flow. The exact option-3 cookie, tenancy, event, ordering,
replay, backpressure, and test requirements are in the
[WebSocket server change specification](../WEBSOCKET_SERVER_CHANGE_SPEC.md).
The [v1 schemas and fixtures](../contracts/websocket/v1/README.md) are contract
inputs only. No `websocket` Cargo feature, dependency, Rust runtime, or example
ships until the server implementation passes security review and a deployed
Achiever canary.

The optional `nats` feature is a distinct backend-to-backend, positions-only
signal, not the blocked four-stream WebSocket contract. It supplies no deal,
account, or tick stream. Its high-level API constructs one exact
account subject and exposes no raw subscribe/client escape hatch. Heterogeneous
JSON is retained and payload identity mismatches are rejected. Core NATS is
ephemeral: it has no SDK sequence/resume/replay contract, and a JetStream-enabled
server does not make a Core subscriber durable. Callers subscribe first and use
`TradingApi::positions(login)` as the authoritative bootstrap/reconnect/error
snapshot. `positions_all()` is not recommended as a polling loop.

AUJ adoption, AUJ-specific lint compliance, live broker compatibility,
production readiness, and deployment are not established by this source-only
matrix.
