# Security and access

## Authentication

The SDK authenticates to RTX5 with manager credentials supplied to `Rtx5ClientBuilder` or `ManagerLoginRequest`. The implemented auth flows are:

| Flow | Implementation | Evidence |
|---|---|---|
| Manager connect (default) | `Rtx5Client::connect()` calls the secure `login_v2` flow: `POST /api/v2/auth/login` with the manager user, password, server, and optional broker ID in the JSON body, so the password never appears in a URL/query string. | `src/client.rs`, `src/modules.rs` |
| Legacy connect (deprecated) | `GET /Connect` with credentials in the query string is retained only via the `#[deprecated]` `AuthApi::connect_manager_legacy` for backends that have not migrated; it is not the default. | `src/modules.rs` |
| V2 login | `POST /api/v2/auth/login` with JSON body containing manager user, manager password, server, and optional broker ID. | `src/modules.rs` |
| Session storage | SDK stores access/refresh material in a private in-memory session protected by `tokio::sync::RwLock`; SDK-owned token strings use best-effort zeroization on replacement/drop. | `src/client.rs` |
| Token extraction | SDK accepts `access_token`, `token`, `session_token`, or `id` fields in that precedence. `Session::refresh_token()` exposes a JSON `refresh_token` or the refresh half of an exact non-empty `<access>\|<refresh>` token. Malformed pipe strings remain opaque. No refresh HTTP endpoint is called. | `src/client.rs` |
| Session use | Session-backed calls authenticate with `Authorization: Bearer` only. The legacy `?id=<token>` query transport has been removed, so the session token is never placed in a URL/query string. | `src/client.rs` |
| Password hashing | Not found in codebase. |
| MFA / TOTP | Not found in codebase. |
| OAuth / SSO | Not found in codebase. |
| CRM user login | Not found in codebase; this repo is a library, not a CRM backend service. |

## Authorization & access control

The SDK does not implement its own RBAC or ABAC engine. Authorization is delegated to RTX5 manager credentials and the manager permissions assigned outside this repo. Existing docs recommend scoped manager rights and separate credentials for high-risk operations. Evidence: `docs/SECURITY.md`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`.

Roles present or described:

| Role | Source | Notes |
|---|---|---|
| Broker CRM backend | Implemented consumer role | The SDK is designed to be called by the backend, not directly by frontend clients. Evidence: `README.md`, `docs/CRM_INTEGRATION.md`. |
| Broker admin | Documented actor | Existing docs describe approval, credential settings, finance approvals, and admin trading controls. Evidence: `docs/CRM_INTEGRATION.md`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`. |
| CRM user / client | Documented actor | Existing docs describe users requesting trading accounts. Evidence: `docs/CRM_INTEGRATION.md`. |
| RTX5 manager credential | Implemented service credential | Manager login/password/server establish session and authorize manager endpoints. Evidence: `src/client.rs`, `src/modules.rs`. |

### Roles / permissions matrix

This matrix combines implemented SDK capabilities with documented CRM-side controls. CRM-side enforcement is not implemented in this repo.

| Resource or action | CRM user / client | Broker admin | CRM backend using manager credential | Evidence |
|---|---|---|---|---|
| Submit account request | Documented as allowed through CRM | Can review/approve | Calls SDK after approval | `docs/CRM_INTEGRATION.md` |
| Test RTX5 connection | No | Documented admin action | Calls `client.connect()` | `docs/CRM_INTEGRATION.md`, `src/client.rs` |
| Save RTX5 credentials/settings | No | Documented admin action | Stores and uses settings outside SDK | `docs/CRM_INTEGRATION.md` |
| Create trading account | No direct SDK access | Approves in documented flow | Calls `/AccountCreate` | `src/modules.rs`, `docs/CRM_INTEGRATION.md` |
| List groups and symbols | No direct SDK access | Documented admin UI action | Calls `/GroupList`, `/SymbolList`, `/SymbolsList`, `/SymbolGet` | `src/modules.rs`, `docs/CRM_INTEGRATION.md` |
| Deposit / withdraw / adjust balance | No direct SDK access | Documented approval required | Calls `/Deposit` or `/BalanceAdjustment` | `src/modules.rs`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md` |
| Send / close / modify orders | No direct SDK access | Documented as disabled by default unless broker enables it | Calls `/OrderSend`, `/OrderClose`, `/OrderModify` | `src/modules.rs`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md` |
| Pull reports | No direct SDK access | Documented admin/reporting use | Calls `/DealHistory`, `/DailyRequest`, `/DailyRequestByGroup` | `src/modules.rs`, `docs/API_COVERAGE.md` |
| Raw endpoint calls | No direct SDK access | Not explicitly assigned | Calls caller-supplied manager endpoint path | `src/modules.rs` |

Recommended manager rights from existing docs:

| CRM feature | Recommended manager right | Evidence |
|---|---|---|
| List groups/symbols | Read-only manager/report permissions | `docs/SECURITY.md` |
| Create trading accounts | `manage_accounts` | `docs/SECURITY.md` |
| Deposit/withdraw/credit | `manage_finances` | `docs/SECURITY.md` |
| Place/close/modify admin orders | `manage_trades` | `docs/SECURITY.md` |
| Create/update groups | `manage_groups` | `docs/SECURITY.md` |
| Export reports | `view_reports` | `docs/SECURITY.md` |

## Data protection

| Area | Observed implementation or guidance | Evidence |
|---|---|---|
| Encryption in transit | TLS is required by default. The crate configures `reqwest` with `rustls-tls`; the builder rejects a plaintext `http://` base for non-loopback hosts unless `allow_insecure_http(true)` is set, and the default client for an `https` base is built with `https_only(true)` so a 30x downgrade to `http://` is also refused. | `docs/SECURITY.md`, `Cargo.toml`, `src/client.rs` |
| Encryption at rest | Not implemented in this repo. Existing docs require the consuming CRM backend to encrypt manager credentials at rest. | `docs/SECURITY.md`, `docs/CRM_INTEGRATION.md` |
| Password hashing | Not found in codebase. |
| Manager password handling | Stored privately in best-effort zeroizing memory after builder configuration; used for secure login. Builder/client `Debug` output redacts it. | `src/client.rs`, `src/modules.rs` |
| Trader password handling | Account creation request includes `master_password` and optional `investor_password`, which are sent as query parameters to `/AccountCreate`. | `src/types.rs`, `src/modules.rs` |
| Session token handling | Stored in best-effort zeroizing SDK-owned memory and sent as a bearer credential. Public `Session` clones can be explicitly cleared with `zeroize::Zeroize`. | `src/client.rs` |
| PII handling | Account creation fields include email, first/last name, phone, country, city, address, ZIP, company, and comment. No masking or redaction implementation is present in this repo. | `src/types.rs` |
| Logging | No runtime logging implementation is present in the SDK. Existing docs specify what the consuming CRM should log and what it must not log. | `docs/SECURITY.md` |
| Redaction | Manual `Debug` implementations redact manager/trader passwords, session token/raw auth payloads, and API error bodies. `Rtx5Error::Api` also redacts the body in `Display`. | `src/client.rs`, `src/types.rs`, `src/error.rs` |

## Secrets management

The SDK does not load secrets from a secret manager directly. It accepts values through builder methods and request structs. Examples and docs read values from environment variables. Values are intentionally omitted here.

| Variable | Purpose | Evidence |
|---|---|---|
| `RTX5_BASE_URL` | RTX5 broker backend base URL | `.env.example`, `examples/*.rs`, `README.md` |
| `RTX5_BROKER_ID` | Broker tenant scope | `.env.example`, `examples/*.rs`, `README.md` |
| `RTX5_MANAGER_LOGIN` | Manager login for CRM integration | `.env.example`, `examples/*.rs`, `README.md` |
| `RTX5_MANAGER_PASSWORD` | Manager password for CRM integration | `.env.example`, `examples/*.rs`, `README.md` |
| `RTX5_SERVER` | RTX5 server address registered for the broker | `.env.example`, `examples/*.rs`, `README.md` |
| `RTX5_DEFAULT_GROUP` | Default account group | `.env.example`, `examples/create_account.rs` |
| `RTX5_DEFAULT_CURRENCY` | Default account currency described in docs | `.env.example`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md` |
| `RTX5_DEFAULT_LEVERAGE` | Default leverage described in docs | `.env.example`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md` |
| `RTX5_TRADER_PASSWORD` | Optional account-creation example password | `examples/create_account.rs` |
| `RTX5_TEST_EMAIL` | Optional account-creation example email | `examples/create_account.rs` |
| `RTX5_TEST_LOGIN` | Finance example target login | `examples/finance.rs` |

Secret manager integration, environment-specific config loading, rotation automation, and encrypted storage are not implemented in this repo. Existing docs state that the consuming CRM backend should store credentials encrypted and rotate manager passwords. Evidence: `docs/SECURITY.md`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`.

## API & application security

| Control | Status | Evidence |
|---|---|---|
| Input validation | Validates required manager fields for secure and legacy login, base URL/policy/response-cap configuration, exact/legacy numeric rules, and selected group/account fields. This is not a complete upstream business-rule validator. | `src/modules.rs`, `src/client.rs` |
| URL/query encoding | Uses `url` query-pair APIs. Request paths are appended beneath the configured base prefix and escape-like path forms are rejected. | `src/client.rs` |
| HTTP error handling | Non-success statuses return `Rtx5Error::Api { status, body }`; `Display` and `Debug` redact the retained body. All bodies are streamed through the configured size cap, and invalid UTF-8 is rejected. | `src/client.rs`, `src/error.rs` |
| CORS | Not found in codebase; this is not a server. |
| Security headers | Not found in codebase; this is not a server. |
| Rate limiting / retry | No client-side request-rate governor is implemented. Classified safe reads retry `429`, `502`, `503`, `504`, connect errors, and timeouts under `RetryPolicy`; `429 Retry-After` delta-seconds and HTTP-date forms are honored within the delay cap. | `src/client.rs`, `src/modules.rs` |
| Request signing | Not found in codebase. |
| CSRF protection | Not found in codebase; this is not a server. |
| SQL injection protection | Not applicable in this repo; no database access is implemented. |
| Dependency scanning | Not found in codebase. |
| CI security checks | Not found in codebase; CI runs format and tests only. | `.github/workflows/ci.yml` |

## Access matrix

| Actor | Can access SDK directly? | Can access RTX5 manager endpoints through this SDK? | Constraints shown in code/docs |
|---|---|---|---|
| Browser frontend | No | No | Docs explicitly say manager credentials and tokens must not reach frontend clients. Evidence: `README.md`, `docs/SECURITY.md`. |
| Mobile app | No | No | Existing security docs prohibit manager credentials in mobile apps. Evidence: `docs/SECURITY.md`. |
| Broker CRM backend | Yes | Yes | Backend creates the SDK client and calls modules. Evidence: `docs/CRM_INTEGRATION.md`, `README.md`. |
| Broker admin | Indirectly through CRM backend | Indirectly through CRM backend | Docs require admin-only settings and approvals; not enforced by SDK code. Evidence: `docs/CRM_INTEGRATION.md`. |
| RTX5 manager credential | N/A | Yes | Upstream RTX5 validates manager login/password/server/broker scope and permissions. Evidence: `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`, `src/modules.rs`. |
| Anonymous caller | No | No | SDK has no public server route; anonymous access would depend on the consuming CRM backend, which is outside this repo. |

## Security gaps & notes

These are neutral observations from the repo as-is:

1. The default `connect()` uses the secure `login_v2` POST-body flow, so manager credentials are no longer placed in a URL/query string. The legacy `GET /Connect` (credentials in the query) remains only as the `#[deprecated]` `connect_manager_legacy` for unmigrated backends. Evidence: `src/client.rs`, `src/modules.rs`.
2. Account creation sends trader passwords as query parameters to `/AccountCreate`. Evidence: `src/modules.rs`.
3. Session-backed requests authenticate with `Authorization: Bearer` only; the session token is no longer placed in an `id` query parameter. Evidence: `src/client.rs`.
4. `Rtx5Error::Api` retains the raw response body on the field, but both `Display` and `Debug` redact it. The body is reachable only through explicit field access or `Rtx5Error::api_body()`; callers exposing it remain responsible for redaction. Evidence: `src/error.rs`, `src/client.rs`.
5. SDK-owned manager password and stored session token strings use best-effort zeroization on replacement/drop. Public `Session`, `ManagerLoginRequest`, `CreateAccountRequest`, and their exact account counterparts implement `zeroize::Zeroize` for caller-invoked clearing. This cannot erase allocator copies, serializer/HTTP buffers, or caller clones. Evidence: `src/client.rs`, `src/types.rs`.
6. Secret-bearing SDK types have manual redacted `Debug`; no structured runtime logging helper is implemented. Evidence: `src/client.rs`, `src/types.rs`, `src/error.rs`.
7. Finite request/connect timeouts are configured on the built-in client. Safe reads automatically retry only bounded connect/timeout failures and statuses `429`, `502`, `503`, `504`; mutations and `RawApi` are not retried. There is no circuit breaker or request-rate governor. Evidence: `src/client.rs`, `src/modules.rs`.
8. No runtime permission enforcement exists inside the SDK; it relies on upstream RTX5 manager permissions and CRM-side authorization. Evidence: `src/modules.rs`, `docs/SECURITY.md`.
9. No dependency vulnerability scanning or secret scanning workflow is present in CI. Evidence: `.github/workflows/ci.yml`.
10. No data-at-rest implementation exists in this repo; encryption at rest is delegated to the consuming CRM backend. Evidence: `docs/SECURITY.md`.

## Transport policy and recovery boundaries

`RetryPolicy::default()` permits two retries (three total safe-read attempts),
uses a 100 ms exponential base delay, and caps delays at 30 seconds. A builder
can replace the policy or disable retries with `max_retries: 0`. Invalid policy
values and a zero response cap are rejected during `build()`.

Safe-read operations are account list/details, group list/get, symbol reads,
market-data reads, positions/orders, and report reads. Authentication,
disconnect, every mutation (including state-changing `GET` endpoints), and both
`RawApi` methods are not automatically retried or reauthenticated.

On the first `401` from a safe read, the SDK coordinates concurrent callers and
performs one secure `POST /api/v2/auth/login` reauthentication when configured
manager credentials are available. It then replays the read once. A second
`401` stops. This is not refresh-token rotation: `Session::refresh_token()` is
an accessor for future contract-backed work, and no refresh endpoint exists in
this crate.

Every success and error body, including authentication and retry attempts, is
incrementally limited to 8 MiB by default. Set
`Rtx5ClientBuilder::max_response_bytes` to choose another non-zero cap. The cap
also applies when callers inject a custom `reqwest::Client`.

Configured base URL path prefixes are preserved. Caller-supplied raw paths
cannot be absolute and cannot contain dot segments, backslashes, embedded query
or fragment text; this keeps `RawApi` beneath the configured prefix.

Idempotency headers do not change replay classification. The SDK supplies or
accepts a stable `Idempotency-Key` for supported mutations, but server-side
de-duplication is not proven or guaranteed by this repository.

WebSocket streaming, typed RTX5 responses, lifecycle wrappers, AUJ adoption,
and broker production readiness are outside this security/source audit and
require authoritative contracts or live validation.
