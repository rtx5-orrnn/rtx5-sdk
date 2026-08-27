# Technical architecture

## Overview

`rtx5-sdk` is an asynchronous Rust library for manager-plane RTX5 APIs. It is
not a server and owns no database, queue, or deployment. `Rtx5Client` builds
prefix-preserving URLs, stores a manager session in memory, applies bounded
response/retry rules, and exposes domain wrappers from `src/modules.rs`.

The crate version remains `0.2.0`. A version value is not a release: no tag,
publication, broker rollout, or live verification is implied by this tree.

## Components

| Component | Responsibility |
|---|---|
| `Rtx5Client` / builder | HTTPS policy, URL safety, bearer session, response cap, retry policy, single-flight token refresh |
| `AuthApi` | Secure login, explicit refresh, feature-gated legacy login |
| `AccountsApi` | POST account creation, account list, typed single/batch details |
| `AccountControlsApi` | Typed restriction set/get/clear |
| `UsersApi` | Secure master/investor password changes |
| `GroupsApi`, `SymbolsApi` | Group and symbol management/reads |
| `MarketDataApi` | Typed last-tick and candle reads; raw tick history |
| `TradingApi` | Typed positions/opened orders/batch positions/deals; unsafe mutations locally blocked |
| `FinanceApi` | Secure POST finance mutations with body-keyed idempotency |
| `ReportsApi` | Typed deal and daily reports |
| `RawApi` | Explicit non-retried escape hatch; caller owns the endpoint contract |

The implementation uses `reqwest` with Rustls, Tokio synchronization,
`serde`/`serde_json`, `rust_decimal`, `thiserror`, `url`, and `zeroize`.

## Authentication and refresh flow

```text
manager credentials
  -> POST /Connect (JSON body)
  -> access + refresh session stored in memory
  -> Authorization: Bearer <access> for manager calls
  -> safe read receives 401
  -> one caller performs POST /api/v1/manager/auth/refresh
  -> access/refresh pair rotates atomically
  -> waiting callers reuse the rotated session
  -> original safe read is replayed once
```

`connect()` and `auth().login_v2(...)` use `POST /Connect`; passwords are not
placed in URLs. The deprecated `GET /Connect` implementation is compiled only
with `insecure-legacy-connect`. For a pipe-form `<access>|<refresh>` token, only
the access half becomes a bearer credential. `auth().refresh()` invokes the same
single-flight refresh operation used for safe-read `401` recovery. Refresh is
controlled and reactive, not a proactive background task.

## Response and decimal model

The authoritative typed read models are:

- `AccountDetails`, `Position`, `Order`, `Deal`, `Tick`, `Candle`, and
  `DailyReport`;
- `AccountRestriction`, `MutationResult`, `PasswordChangeResult`,
  `PermissionInfo`, `ApiErrorBody`, and finance idempotency results.

Batch reads cover `/AccountDetailsMany`, `/PositionsAll` (with optional
pagination), and `/DealRequestByLogins`. Some endpoints remain deliberately
untyped, including account lists, account creation, groups, symbols, and tick
history, because this work did not establish authoritative response schemas for
them.

`DecimalValue` stores `rust_decimal::Decimal`. It accepts decimal strings and
the lexical representation of JSON number tokens, and serializes as a decimal
string under ordinary serde. Secure finance builders emit validated JSON numbers
because those backend routes require numeric fields. This avoids introducing
new `f64` conversion inside the SDK, but cannot recover precision an upstream Go
service already lost through `float64` before serializing its response.

Legacy public `f64` request DTOs and methods remain source-compatible in 0.2.0.
Exact variants are available where the verified mutation contract supports
them. This is standard Rust compatibility work, not a claim of AUJ-specific lint
compliance.

## Mutation transport classification

| Operation | Transport | Replay/idempotency rule |
|---|---|---|
| Account creation | `POST /AccountCreate` JSON | Never automatically replayed; no server idempotency claim |
| Create and deposit | No request | `UnsupportedSecureTransport`; secure POST contract missing |
| Restriction set/clear | Proven state-changing GET | Never replayed; no password or money field |
| Password change | `POST /UserPasswordChange` JSON | Never replayed; secret-redacted path |
| Order send/close/modify | No request | `UnsupportedSecureTransport`; secure POST contracts missing |
| Deposit/withdraw/adjust/transfer | `POST /api/v1/manager/transactions/*` JSON | Key carried in body and header; controlled auth replay uses identical key/payload |
| Group create/update | POST JSON | No universal server idempotency promise |

Finance callers should keep one stable key for one logical mutation and retry
only with an identical payload. The server can report `new`, `replayed`, or
`conflict` disposition through the typed finance response. This contract is
specific to the secure finance routes; the SDK does not claim every RTX5 server
or endpoint implements de-duplication.

## Read retry classification

Account details/list, restriction get, group/symbol reads, typed market data,
positions/opened orders/batch reads, and reports use bounded safe-read retries
and one controlled replay after refresh. Login, explicit mutations, disconnect,
and `RawApi` are not automatically transport-retried. Classifying by operation
rather than HTTP verb is required because several source-verified mutations use
GET.

## Lifecycle and streaming boundaries

Restrictions and both password types are implemented. Account disable and
trading halt/resume are not implemented because no independent authoritative
read-back contract was verified; restrictions must not be advertised as an
equivalent halt/resume lifecycle.

The legacy manager backend registers `/OnTick`, `/OnPositionUpdate`,
`/OnDealUpdate`, and `/OnAccountUpdate`, but this crate intentionally ships no
WebSocket client:

- the upgrade handler currently accepts only the deprecated query token, which
  conflicts with the SDK rule that secrets do not go in URLs;
- raw forwarded events have no authoritative exhaustive versioned schema;
- no stable universal sequence, event identity, replay cursor, or delivery
  guarantee exists.

The proposed `/manager/ws/v1` specification and shared schemas/fixtures define
secure non-query cookie authentication and an authoritative event boundary, but
they do not establish that the server implementation is approved, deployed, or
compatible. These streams therefore remain `blocked-contract`. The SDK does not
promise gap detection, duplicate protection, gap-free delivery, authoritative
reconnect, or live stream compatibility.

The selected future authentication design is option 3: explicit cookie
login/refresh/logout routes issue backend-held HttpOnly same-origin cookies,
and the upgrade consumes one validated cookie principal. Authentication alone
does not unblock streaming; exact tenant scoping, a versioned event envelope,
per-scope ordering, loss signaling, and replay or explicit reconciliation are
also required. See the
[WebSocket real-time guide](../WEBSOCKET_REALTIME_GUIDE.md) and
[server change specification](../WEBSOCKET_SERVER_CHANGE_SPEC.md). No
`websocket` feature, dependency, Rust source, or example is added until the
server passes security review and the deployed Achiever contract is verified.

With the optional `nats` feature, a CRM/AUJ backend can separately consume an
exact `rtx5.positions.<login>` Core NATS subject using dedicated NATS auth. This
positions-only signal supplies no deal, account, or tick stream, does not alter
the HTTP client trust domain, and does not unblock either the legacy query-token
routes or the proposed secure four-stream protocol. The Core subscriber
preserves heterogeneous JSON and is a low-latency change signal only. It emits
reconciliation markers for bootstrap, reconnect,
transport/status loss, and invalid identity/payload; the consumer then reads the
authoritative account snapshot through `TradingApi::positions(login)`. Core NATS
has no durable consumer, acknowledgment, sequence, resume, or replay state here.

## Security and operational boundaries

Request paths cannot escape the configured base prefix, response bodies are
bounded, and errors/debug output redact SDK-owned secrets and response bodies.
Zeroization is best-effort memory hygiene rather than proof that every allocator,
serializer, transport, or caller clone erased all copies.

This repository alone does not establish AUJ adoption or compliance, production
readiness, broker permissions, live endpoint compatibility, licensing approval,
or deployment status. Those claims require their own consuming-repository,
policy, credentialed runtime, and release evidence.

## CI and release gates

GitHub Actions installs stable Rust with `rustfmt` and `clippy`, then runs:

```text
cargo fmt --all -- --check
cargo check --all-targets --all-features
cargo test --all-targets --all-features
cargo clippy --all-targets --all-features -- -D warnings
```

The crate may be tagged only after the exact commit passes review and these
gates, and after both local and remote tag absence are checked. CI does not
create or push a tag.
