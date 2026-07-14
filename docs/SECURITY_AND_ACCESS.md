# Security and access

## Authentication

The SDK authenticates to RTX5 with manager credentials supplied to `Rtx5ClientBuilder` or `ManagerLoginRequest`. The implemented auth flows are:

| Flow | Implementation | Evidence |
|---|---|---|
| Manager connect (default) | `Rtx5Client::connect()` calls the secure `login_v2` flow: `POST /api/v2/auth/login` with the manager user, password, server, and optional broker ID in the JSON body, so the password never appears in a URL/query string. | `src/client.rs`, `src/modules.rs` |
| Legacy connect (deprecated) | `GET /Connect` with credentials in the query string is retained only via the `#[deprecated]` `AuthApi::connect_manager_legacy` for backends that have not migrated; it is not the default. | `src/modules.rs` |
| V2 login | `POST /api/v2/auth/login` with JSON body containing manager user, manager password, server, and optional broker ID. | `src/modules.rs` |
| Session storage | SDK stores the returned token in an in-memory `Session` protected by `tokio::sync::RwLock`. | `src/client.rs` |
| Token extraction | SDK accepts `access_token`, `token`, `session_token`, or `id` fields. A non-JSON 2xx body is accepted as an opaque token only when it is small and non-markup; HTML/markup or oversized bodies (e.g. a WAF/maintenance page returned with `200`) are rejected, not wrapped as a token. | `src/client.rs` |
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
| Manager password handling | Stored on the client object in memory after builder configuration; used for connect calls. | `src/client.rs`, `src/modules.rs` |
| Trader password handling | Account creation request includes `master_password` and optional `investor_password`, which are sent as query parameters to `/AccountCreate`. | `src/types.rs`, `src/modules.rs` |
| Session token handling | Stored in process memory and added to session-backed requests. | `src/client.rs` |
| PII handling | Account creation fields include email, first/last name, phone, country, city, address, ZIP, company, and comment. No masking or redaction implementation is present in this repo. | `src/types.rs` |
| Logging | No runtime logging implementation is present in the SDK. Existing docs specify what the consuming CRM should log and what it must not log. | `docs/SECURITY.md` |
| Redaction | Not found in codebase. |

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
| Input validation | Limited validation for non-empty manager user, password, and server before `/Connect`; base URL parsing through `url::Url`; otherwise caller-supplied values are passed through to upstream endpoints. | `src/modules.rs`, `src/client.rs` |
| URL/query encoding | Uses `url` query-pair APIs to append query parameters. | `src/client.rs` |
| HTTP error handling | Non-success statuses return `Rtx5Error::Api { status, body }`. | `src/client.rs`, `src/error.rs` |
| CORS | Not found in codebase; this is not a server. |
| Security headers | Not found in codebase; this is not a server. |
| Rate limiting | Not found in codebase. Existing docs mention a possible upstream rate-limited error case only. | `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md` |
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
4. `Rtx5Error::Api` retains the raw response body on the field, but its `Display` redacts the body (showing only the status and a byte count) so logging the error never leaks tokens/PII. The body is reachable for programmatic inspection only via the explicit `Rtx5Error::api_body()` accessor. Evidence: `src/error.rs`, `src/client.rs`.
5. The SDK stores manager credentials and session token in process memory and does not implement zeroization. Evidence: `src/client.rs`.
6. No redaction or structured logging helper is implemented in the SDK. Evidence: repository source tree.
7. Finite request and connect timeouts are configured by default on the built-in client (a hung backend fails fast rather than blocking the caller). Rate limiting, automatic retry, and circuit breaking are not configured by default; a caller that needs them supplies its own `reqwest` client. State-changing calls additionally send an `Idempotency-Key` (which the caller can pin across its own retries via the `*_with_idempotency_key` methods). Evidence: `src/client.rs`, `src/modules.rs`, `Cargo.toml`.
8. No runtime permission enforcement exists inside the SDK; it relies on upstream RTX5 manager permissions and CRM-side authorization. Evidence: `src/modules.rs`, `docs/SECURITY.md`.
9. No dependency vulnerability scanning or secret scanning workflow is present in CI. Evidence: `.github/workflows/ci.yml`.
10. No data-at-rest implementation exists in this repo; encryption at rest is delegated to the consuming CRM backend. Evidence: `docs/SECURITY.md`.
