# RTX5 SDK — FIXES NEEDED

**Run:** 2026-06-06-rtx5-sdk · **Crate:** `rtx5-sdk` (Rust)
**Sources of truth (verified read-only audit of the Go backend):** `discovery/CONTRACT.md`, `discovery/capabilities.json`, `discovery/security-exclusions.md`, plus independently re-verified backend handlers (`connection.go`, `session.go`, `main.go`, and the per-domain handlers cited in each row).

## Purpose

This document is the consolidated fix list required to build an **MT-manager-style RTX5 SDK**, limited strictly to functionality that is **actually present in the RTX5 backend**. It is a fix list, not a feature wishlist: every item below maps to (1) a behavior the Go backend really implements, with handler/migration evidence, and/or (2) a real defect in the shipped SDK (`src/client.rs`, `src/modules.rs`, `src/types.rs`, `src/error.rs`, `src/lib.rs`). Nothing here invents backend functionality. Items the backend does not implement (e.g. trader-side PAMM/MAM/KYC) are explicitly recorded as out of scope, and security-sensitive endpoints are placed on the DENYLIST so they are never generated.

## Legend

**Severity**
- **blocker** — must fix before any release.
- **major** — must fix before GA.
- **minor** — should fix, non-gating.

**Auth types** (contract vocabulary)
- `public` — no credentials required.
- `manager-session` — Manager Bearer token from `/Connect` (preferred transport: `Authorization: Bearer`, never `?id=`).
- `manager` — Gateway JWT with role `manager`/`admin`.
- `trader-jwt` — Gateway trader JWT; out of the manager-SDK default scope (ships only behind a `trader` feature).
- `n/a` — in-memory / transport hygiene; no backend endpoint.

**Feature gates** (Cargo features; default surface = none of these)
- **[admin]** — compile behind the `admin` feature; absent from the default public surface.
- **[dealer]** — dealer-desk ops, behind `admin`/`dealer`.
- **[lp-admin]** — routing/LP control, behind a dedicated stricter `lp-admin` feature.
- **[trader]** — gateway trader-jwt surface, behind a non-default `trader` feature.
- **[DENYLIST]** — never generate; listed only so the implementer does not build it.

**Surface tags (plugins):** [mgr] = Manager Backend `manager-session`; [gw-trader] = Gateway `trader-jwt`; [gw-mgr] = Gateway `manager`-auth; [gw-public] = Gateway public route.

**Current-SDK state:** **none** (no method) · **partial** (method exists, untyped) · **WRONG** (method exists but calls an insecure/legacy/DENYLIST endpoint and must be re-pointed).

---

## Table of Contents

1. [Foundation / Cross-Cutting Fixes (F1–F15)](#1-foundation--cross-cutting-fixes-f1f15)
   - [Backend reality this section is built on](#backend-reality-this-section-is-built-on)
   - [Current-SDK defects repaired here](#current-sdk-defects-repaired-here)
   - [Foundation fix table](#foundation-fix-table)
   - [Foundation: out of scope](#foundation-out-of-scope)
2. [Core Domain Fixes (C1–C9 cross-cutting + per-domain)](#2-core-domain-fixes)
   - [C0. Cross-cutting fixes that gate ALL core-domain methods (C1–C9)](#c0-cross-cutting-fixes-that-gate-all-core-domain-methods-c1c9)
   - [C1. auth / session](#c1-auth--session)
   - [C2. accounts](#c2-accounts)
   - [C3. groups](#c3-groups)
   - [C4. group-symbols](#c4-group-symbols)
   - [C5. symbols](#c5-symbols)
   - [C6. market_data](#c6-market_data)
   - [C7. trading](#c7-trading)
   - [C8. finance_transactions](#c8-finance_transactions)
   - [C9. reports_analytics](#c9-reports_analytics)
   - [C10. risk_exposure](#c10-risk_exposure)
   - [C11. account_controls](#c11-account_controls)
   - [C12. routing_lp (admin-only)](#c12-routing_lp-admin-only)
   - [C13. users_managers_roles](#c13-users_managers_roles)
   - [C14. currency_fx](#c14-currency_fx)
   - [Core: module wiring summary](#core-module-wiring-summary)
3. [Plugin Module Fixes (P1–Pn)](#3-plugin-module-fixes)
   - [P-group A: CONFIRMED plugin modules](#p-group-a-confirmed-plugin-modules)
   - [P-group B: PARTIAL modules — manager-side only](#p-group-b-partial-modules--manager-side-only)
   - [P-group C: plugins_lifecycle](#p-group-c-plugins_lifecycle)
4. [DENYLIST — endpoints the SDK must NEVER surface](#4-denylist--endpoints-the-sdk-must-never-surface)
5. [Appendix — Backend issues to flag to the backend team](#5-appendix--backend-issues-to-flag-to-the-backend-team)

---

# 1. Foundation / Cross-Cutting Fixes (F1–F15)

Cross-cutting fixes the SDK needs because of how the RTX5 Manager Backend auth/security model actually works, plus concrete defects in the current SDK. Every item maps to a real backend behavior and/or a real shipped-SDK defect.

## Backend reality this section is built on

| Fact | Backend evidence |
|---|---|
| `Connect` accepts **POST /Connect with JSON** `{user,password,server}` (preferred) and a **deprecated GET** path that logs a DEPRECATED warning. | `connection.go:104` `func (h *Handler) Connect`; POST branch decodes `body.Password` at `connection.go:111-119`; GET branch logs `"DEPRECATED: /Connect via GET exposes password in URL"` at `connection.go:122-127`. |
| `broker_id` is resolved **server-side** from `manager_accounts`, never trusted from the client; non-admin managers are bound to a `broker_servers` row owned by that `broker_id`. | `connection.go:157` `SELECT ... COALESCE(broker_id,'') FROM manager_accounts WHERE login=$1`; tenant binding `connection.go:254` `SELECT EXISTS(... broker_servers WHERE broker_id=$1 AND server_ip=$2 AND enabled=true)`. |
| Login returns a **pipe-separated** `access_token\|refresh_token` from `CreateSession()`. | `session.go:188` `return token + "\|" + refreshToken`; the JSON HTTP response at `connection.go:271-277` exposes the access portion under field name **`token`** (NOT `access_token`) plus `refresh_token` (i.e. `splitToken` parts[0]/parts[1]); `splitToken` at `connection.go:402`. |
| Auth is sent as **`Authorization: Bearer <access>`** (preferred); **`?id=<token>` is deprecated** and triggers `Deprecation` + `X-Deprecation-Notice` response headers. Server strips a `\|refresh` suffix if a client sends the full pipe string. | `session.go:62-75` (Bearer preferred, `?id=` fallback), `session.go:85-87` (strip after `\|`), `session.go:90-98` (deprecation headers + warning log). |
| **Token refresh** is `POST /api/v1/manager/auth/refresh` (body `{refresh_token}`), with `/api/v1/auth/refresh` + `/api/v2/auth/refresh` aliases; `/api/v1/manager/auth/me` returns session info. | `main.go:1327` `r.Post("/api/v1/manager/auth/refresh", h.RefreshToken)`, aliases `main.go:1328-1329`, `main.go:1330` `...Get("/api/v1/manager/auth/me", h.SessionInfo)`. |
| Access TTL ~1h, refresh ~24h; refresh **does not rotate** the old refresh token (replayable 24h). | `security-exclusions.md` §(a) Tokens, finding **S6**. |
| Admin login bypasses tenant isolation; legacy GET money-movement and `RawApi` arbitrary paths bypass `broker_id` scoping. | `security-exclusions.md` §(a) ADMIN (DENYLIST), §(b) S5, §(c) DENYLIST items 2, 6, 12, 14. |

## Current-SDK defects repaired here

- **Login uses deprecated/insecure GET /Connect with password in the query string.** `modules.rs:122-134` builds `query = [("user",..),("password",..),("server",..)]` and calls `request(Method::GET, "/Connect", query, ...)`. Password is placed in the URL.
- **Every authed call attaches `?id=<token>` (deprecated transport).** `client.rs:103-112` `get_with_session` does `query.insert(0, ("id", token.clone()))`; same in `post_json_with_session` `client.rs:114-124`. The bearer header is also set, but the deprecated query token is sent regardless and triggers backend deprecation headers/warnings.
- **Secrets held as plain `Option<String>` for the client's lifetime and derive `Debug`.** `client.rs:15-23` (`Inner` holds `manager_login`, `manager_password`), `client.rs:14` `#[derive(Debug)]` on `Inner`; `ManagerLoginRequest` derives `Debug` at `types.rs:4`. Password is also cloned into the login request (`client.rs:64-65`, `client.rs:72-78`).
- **No HTTPS enforcement at `build()`.** `client.rs:216-233` parses any scheme; `http://` is accepted.
- **No `broker_id` scoping/validation on authed calls.** `get_with_session`/`post_json_with_session` send no `broker_id` and assert nothing about `session.broker_id`.
- **No `Idempotency-Key` on any mutation.** `accounts().create_*` and finance methods send plain GETs (`modules.rs:178-190`, `modules.rs:348-381`).
- **No `X-Request-Id` on any call.** `request()` (`client.rs:126-152`) sets no correlation header.
- **`RawApi` is public and ships arbitrary-path access.** `lib.rs:13-16` re-exports `RawApi`; `modules.rs:420-433` exposes `get`/`post_json` on any path (DENYLIST item 14).
- **All responses are untyped `serde_json::Value`.** Every method in `modules.rs` returns `Result<Value>`.
- **Errors echo full response bodies (credential/PII leak).** `error.rs:13-17` `Api { status, body: String }` carries the entire backend body verbatim; `client.rs:148` stuffs the full `text` into it.
- **No token cache / refresh / re-auth-on-401.** `connect()` overwrites the session; there is no `refresh()` and no 401 recovery anywhere.
- **Finance methods wrap DENYLISTED legacy GET money-movement.** `modules.rs:352` `/Deposit`, `modules.rs:363` `/BalanceAdjustment` — both on the exclude list (`security-exclusions.md` §(c) item 12). The secure JSON path is `POST /api/v1/manager/transactions/*` (CONTRACT §7).

## Foundation fix table

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **F1** | **Switch login to `POST /Connect` (JSON body); delete the GET login path.** Replace the GET call with `request(POST, "/Connect", [], Some(json!({"user","password","server","broker_id"?})))`. Tolerate both response shapes (JSON `access_token`/`refresh_token` and raw pipe string). Keep `POST /api/v1/manager/auth/login` and `POST /api/v2/auth/login` only as explicit aliases. Current SDK calls `GET /Connect` with password in query (`modules.rs:122-134`) → plaintext password leaks to access logs/history/referrers/proxies (S1). | `POST /Connect`; aliases `POST /api/v1/manager/auth/login`, `POST /api/v2/auth/login` | public | `connection.go:104-127` (POST preferred, GET deprecated); CONTRACT §1 (`POST /Connect` safe, `GET /Connect` exclude); `security-exclusions.md` S1, S10. | **blocker** |
| **F2** | **Bearer-only auth; remove `?id=` query token entirely.** Delete `query.insert(0,("id",token))` from `get_with_session`/`post_json_with_session`. Keep `reqwest::bearer_auth(access)` only; split the cached pipe token and send only the access half. Provide no public API that accepts a token in the query. Current SDK injects `?id=` on every authed call (`client.rs:109`, `client.rs:121`), triggering backend `Deprecation`/`X-Deprecation-Notice` + warning log (S2). | all `manager-session` calls | manager-session | `session.go:62-98`; CONTRACT §5 ("Force `Authorization: Bearer`, never `?id=`"); `security-exclusions.md` S2. | **blocker** |
| **F3** | **Typed token model: split + cache `access\|refresh`; stop guessing token fields.** New `TokenPair { access: SecretString, refresh: SecretString, expires_at }` held by `Session`. Split raw pipe string on the first `\|`; or read `access_token`/`refresh_token` from JSON. Derive `expires_at` (default 1h) for single-flight refresh (F8). Current SDK extracts a single `token` via heuristics (`client.rs:167-175`) and discards the refresh token. | consumes `POST /Connect` / refresh response | n/a | `session.go:186-188`, `connection.go:271-276`; `security-exclusions.md` §(a) Tokens. | **major** |
| **F4** | **Secret handling: `secrecy`/`zeroize` for login, password, tokens; redacted `Debug`.** Wrap password and both tokens in `SecretString`/`Zeroizing<String>`; wipe on drop. Remove `#[derive(Debug)]` from credential structs; custom `Debug` renders `***REDACTED***`. `#[serde(skip)]` secret fields; clear password from the login request right after send. Current: `Inner`/`ManagerLoginRequest` derive `Debug` with plain secrets (`client.rs:14-23`, `types.rs:4-11`); password cloned into request (`client.rs:64-65`) (S3 + S9). | n/a (in-memory hygiene) | n/a | `client.rs:14-23`, `client.rs:64-65`, `types.rs:4-11`; `security-exclusions.md` S3, S9, §(d) principles 1–2. | **blocker** |
| **F5** | **Truncate error response bodies; normalize errors into a typed enum.** Truncate body to ~100 chars before storing. Parse the MT exception (`retcode`/`MT_RET_ERR_*` + message) into typed variants (`Auth`, `Permissions`, `Params`, `RateLimited`, `LicenseWarning`, `Server`). Surface `X-Request-Id` (F10) and `Deprecation`/license headers (F14). Current: `Api { status, body: String }` carries the entire backend body verbatim (`error.rs:13-17`, `client.rs:147-149`) → account-data/echoed-input leak (S9). | all (error path) | n/a | `error.rs:13-17`, `client.rs:147-149`; `writeExc`/`WriteExceptionResult` at `connection.go:130`, `session.go:80-81`, `session.go:109`; `security-exclusions.md` S9, S11, §(d) principles 1, 7, 11. | **major** |
| **F6** | **Enforce HTTPS at `build()`; gate insecure HTTP behind a loud dev-only feature.** After `Url::parse`, return `Rtx5Error::InsecureScheme` unless `scheme == "https"`. Provide a `#[cfg(feature = "insecure-http-development-only")]` bypass that logs loudly. Validate certs by default (no `danger_accept_invalid_certs`). Current `build()` accepts any scheme (`client.rs:216-233`); backend `broker_servers.protocol` can default to `http`, so the SDK must be the guardrail (S7). | n/a (transport) | n/a | `client.rs:216-233`; `security-exclusions.md` S7, §(d) principle 4. | **major** |
| **F7** | **`broker_id` scoping + validation on every authed call.** Capture `broker_id` from login into `Session.broker_id`; on every authed call assert the target matches it and refuse cross-broker `login`/`group` arguments. Do not invent a broker_id query param the backend does not read — scope is an SDK-side guard plus passing `broker_id` only where the contract documents it (login). Never wrap admin login (DENYLIST). Backend resolves `broker_id` server-side (`connection.go:157`, `connection.go:254`); SDK currently sends/asserts nothing (S5). | all `manager-session` calls | manager-session | `connection.go:157`, `connection.go:254`; CONTRACT §1 (broker_id resolved from session); `security-exclusions.md` S5, §(c) item 6, §(d) principle 5. | **major** |
| **F8** | **Token cache + single-flight refresh + re-auth on 401.** Add `client.refresh()`; single-flight guard (`tokio::sync::Mutex`/`OnceCell`) around refresh; on any authed 401/403 refresh once and retry exactly once, else re-`connect()`. Rate-limit ≤1/10s; treat a successful refresh as locally invalidating the prior refresh token; never reuse a stale refresh token (backend does not rotate, S6). Endpoint exists but SDK never calls it; access TTL ~1h breaks long-lived clients. | `POST /api/v1/manager/auth/refresh` (body `{refresh_token}`); aliases `/api/v1/auth/refresh`, `/api/v2/auth/refresh` | manager-session (refresh token in body) | `main.go:1327-1330`; `session.go:191-205` (`RefreshSession`); CONTRACT §1 refresh rows; `security-exclusions.md` S6, §(d) principle 8. | **major** |
| **F9** | **Auto `Idempotency-Key` on account creation and all financial mutations.** Generate a UUID `Idempotency-Key` per logical mutation, store locally, reuse on retry. Apply to create/deposit/withdraw/credit/transfer. (Per F12, route money movement through the secure JSON endpoints.) `AccountCreate` is non-idempotent server-side and secure transaction endpoints have no server dedup; current SDK sends no key (`modules.rs:178-190`) (S8). | `GET /AccountCreate`, `GET /AccountCreateAndDeposit`; `POST /api/v1/manager/transactions/{deposit,withdraw,credit,transfer}` | manager-session | CONTRACT §2 (AccountCreate "REQUIRE Idempotency-Key"), §7 ("Idempotency-Key required"); `capabilities.json` accounts/finance_transactions ("No idempotency key server-side"); `security-exclusions.md` S8, §(d) principle 6. | **major** |
| **F10** | **Attach a unique `X-Request-Id` to every call.** Generate a UUID `X-Request-Id` per call; include it in the returned error (F5). Keep it secret/PII-free. No correlation header is set today (`client.rs:126-152`), making support/tracing impossible and complicating idempotency retries. | all | n/a | `client.rs:126-152` (no header set); `security-exclusions.md` §(d) principle 7. | **minor** |
| **F11** | **Remove `RawApi` from the public surface.** Drop `RawApi` from `pub use` in `lib.rs:13-16`; mark `#[doc(hidden)]` and `pub(crate)`, available only to internal integration tests; keep its calls behind the same Bearer/broker_id middleware. `RawApi::get/post_json` accept any path with no `broker_id` scoping and can reach DENYLISTED routes (admin login, central-LP, money-movement); publicly re-exported today (`lib.rs:13-16`, `modules.rs:420-433`) (S5 + DENYLIST item 14). | arbitrary path (that is the problem) | — | `lib.rs:13-16`, `modules.rs:420-433`; `security-exclusions.md` §(c) item 14, S5. | **major** |
| **F12** | **Replace legacy GET money-movement wrappers with secure JSON transaction endpoints.** Delete `/Deposit` + `/BalanceAdjustment` GET wrappers; implement `deposit/withdraw/credit/transfer` as POST to `/api/v1/manager/transactions/*` with typed bodies + `Idempotency-Key` (F9) + typed responses (F13). Keep read-only `finance().bulk_op_status()` (`GET /BulkOperationStatus`) as the only GET. Current SDK wraps DENYLISTED `modules.rs:352` `GET /Deposit`, `modules.rs:363` `GET /BalanceAdjustment`. | `POST /api/v1/manager/transactions/{deposit,withdraw,credit,transfer}` | manager-session | `modules.rs:348-381`; CONTRACT §7 (transactions = secure path, legacy GET = exclude); `capabilities.json` finance_transactions; `security-exclusions.md` §(c) item 12. | **major** |
| **F13** | **Typed response structs replacing `serde_json::Value` (cross-cutting framework).** Define a shared deserialization layer recognizing the MT exception envelope and mapping success bodies into typed DTOs (start with cross-cutting `Session`, `TokenPair`, `SessionInfo`, transaction receipts; per-domain DTOs owned by Core/Plugins). Public methods return `Result<TypedDto>`/`Result<Rtx5Response<T>>`, not `Value`. For UNVERIFIED long-tail endpoints, keep a typed-but-permissive struct + `// UNVERIFIED: confirm handler at integration`. Every public method returns `Result<Value>` today. | all (response shape) | — | `modules.rs` (all `Result<Value>`); envelope `connection.go:130`, `session.go:80-81`; CONTRACT §15 (UNVERIFIED handling); `security-exclusions.md` §(d) principle 12. | **major** |
| **F14** | **Surface license + deprecation warnings instead of failing/ignoring.** Read response headers for `Deprecation`/`X-Deprecation-Notice` and any license warning; surface them as structured non-fatal warnings on the result/error (F5). Never panic on a license edge case. Backend login is fail-open if the platform license is missing (logs a warning) and emits deprecation signals for legacy transports; the SDK ignores all of this (S10 + S11). | all (`license:current` fail-open; `?id=`/GET login emit deprecation signals) | — | `session.go:90-98` (deprecation headers); `security-exclusions.md` §(a) "License & brute-force" (fail-open), S10, S11, §(d) principle 11. | **minor** |
| **F15** | **Least-privilege feature gating for `admin-only`; never generate DENYLIST endpoints.** Add cargo features `admin`, `dealer`, `lp-admin`, `trader` (default = none). `admin-only`/`dealer`/`lp-admin` methods compile only under their feature and are absent from the default build. DENYLIST endpoints (admin login, central-LP, `/internal/provision/*`, `/UserPasswordCheck`, plugin install/uninstall, legacy GET money-movement, inbound TradingView webhook) are never generated at all. The framework must exist before other sections add admin methods. | admin-only rows across CONTRACT §§2–13; DENYLIST §14 / §(c) | varies | CONTRACT §14, §§2–13 `admin-only` rows; `security-exclusions.md` §(c) DENYLIST, §(d) principle 12. | **major** |

## Foundation: out of scope

- **Trader-side surfaces the backend lacks.** Per `capabilities.json`, **PAMM/MAM** (`status: partial`) and **KYC/AML** (`status: partial`) have *manager-side* handlers only (`handlers/pamm_mam.go` + migration 032; `handlers/kyc.go` + migration 029) and **no trader-facing API** in the gateway. The SDK wraps only the manager surface; there is nothing to build on the trader side because the backend does not implement it (CONTRACT §15.1–15.2).
- **Per-domain DTOs and method-by-method endpoint wiring** (accounts, groups, symbols, trading, finance detail, reports, risk, routing, messaging) are owned by the Core/Plugins sections; F13 only establishes the cross-cutting typed-response framework.
- **Server-side defects the SDK can only mitigate, not fix:** plaintext API-key storage (S4) and refresh-token non-rotation (S6) are backend issues flagged to the broker team; the SDK side of each is covered by F4/F8. See the [Appendix](#5-appendix--backend-issues-to-flag-to-the-backend-team).

---

# 2. Core Domain Fixes

Concrete, actionable fixes to wrap the **existing** manager-core backend domains, MT-manager style. Every fix names: SDK method · backend endpoint (method+path) · auth type · the concrete change. Backend evidence is cited per domain (handler file and/or migration) from the discovery artifacts.

## C0. Cross-cutting fixes that gate ALL core-domain methods (C1–C9)

These apply to every method below; without them the typed wrappers are unsafe. (They restate the Foundation fixes from the Core-domain perspective and carry their own per-domain evidence.)

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C1** | **Login over POST.** `AuthApi::connect_manager` (`modules.rs:131-134`) currently calls `GET /Connect` with `user/password/server` in the query string (**WRONG**). Re-point to `POST /Connect` with JSON body `{user,password,server,broker_id?}`; delete the GET path. | `POST /Connect` (GET `/Connect` = exclude) | public | CONTRACT §1 (POST preferred; GET = `exclude`); `security-exclusions.md` S1 (blocker), §a. | **blocker** |
| **C2** | **Bearer-only auth, kill `?id=`.** `client.rs:103-124` (`get_with_session`/`post_json_with_session`) insert `("id",token)` into the query of every authed call (**WRONG**). Send token only as `Authorization: Bearer`; remove the `query.insert(0,("id",token))` lines; strip `id` from the `token_from_value` fallback. | all `manager-session` calls | manager-session | CONTRACT §5 ("Force `Authorization: Bearer`, never `?id=`"); `security-exclusions.md` S2 (blocker), §d.3. | **blocker** |
| **C3** | **Typed responses.** Every method returns `serde_json::Value` (all of `modules.rs`) (**WRONG/partial**). Introduce typed response structs per domain (`#[derive(Deserialize)]`); methods return `Result<T>`. Keep a `raw()`-only escape hatch. | all (response shape) | — | All `confirmed` modules in `capabilities.json` have stable backing tables → typed models are well-defined. | **major** |
| **C4** | **TLS-only `build()`.** `Rtx5ClientBuilder::build` (`client.rs:216-233`) accepts any scheme (**WRONG**). Reject non-`https://` `base_url`; gate `http` behind a loud `insecure-http-development-only` feature. | n/a (transport) | n/a | `security-exclusions.md` S7 (major), §d.4. | **major** |
| **C5** | **Secret redaction + zeroize.** `Inner` and `ManagerLoginRequest` derive `Debug` (`client.rs:14`, `types.rs:4`); password is `Option<String>` held for client lifetime (**WRONG**). Custom `Debug` printing `***REDACTED***`; store secrets in `secrecy::SecretString`/`zeroize`; clear password right after login send. | n/a (in-memory hygiene) | n/a | `security-exclusions.md` S3 (blocker), S9 (major), §d.1-2. | **blocker** |
| **C6** | **`broker_id` scoping middleware.** `request()` accepts arbitrary paths with no `broker_id` assertion (**none**). Inject/assert `session.broker_id` on every authed call; block cross-broker. | all `manager-session` calls | manager-session | `security-exclusions.md` S5 (major), §d.5. | **major** |
| **C7** | **Idempotency-Key.** **none.** Auto-generate a UUID `Idempotency-Key` header for account creation and all finance mutations. | `GET /AccountCreate`, `/AccountCreateAndDeposit`; `POST /api/v1/manager/transactions/*` | manager-session | `security-exclusions.md` S8 (major), §d.6; CONTRACT §2, §7. | **major** |
| **C8** | **Hide `RawApi`.** `RawApi::get/post_json` are public (`lib.rs:13-16`, `modules.rs:420-433`) (**WRONG**). Mark `#[doc(hidden)]`, exclude from public surface (internal/test only). | arbitrary path | — | `security-exclusions.md` §c.14, S5. | **major** |
| **C9** | **Single-flight refresh.** No `refresh()` exists (**none**). Add `client.refresh()`; serialize refreshes; on 401/403 fall back to `connect()`. | `POST /api/v1/manager/auth/refresh` | manager-session | CONTRACT §1; `security-exclusions.md` S6 (major), §d.8. | **major** |

---

## C1. auth / session

**Backend evidence:** `connection.go`, `session.go`; tables `manager_accounts`, `broker_servers`, `brokers` (`capabilities.json` `auth`). CONTRACT §1.
**Current SDK:** `connect_manager` (GET, **WRONG** — C1), `login_v2` (POST, present), `disconnect` present (`client.rs:82`). All others **none**.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-AUTH-1** | Switch `connect()` to POST `/Connect` (see C1). | `POST /Connect`; aliases `POST /api/v1/manager/auth/login`, `POST /api/v2/auth/login` | public | CONTRACT §1; `security-exclusions.md` S1. | **blocker** |
| **C-AUTH-2** | Add `refresh()` → POST refresh, body `{refresh_token}` (C9). Note the asymmetry: `connect()` (Connect) returns the **pipe-separated** `access\|refresh` string from `CreateSession()`, which when split yields the access half (exposed in the JSON response under field name `token`, NOT `access_token`) and `refresh_token`; but `refresh()` returns **only** a new `access_token` (`{access_token, expires_in, token_type}`) and **no** new `refresh_token` — the SDK must reuse the same refresh token on subsequent refreshes (S10, S6). | `POST /api/v1/manager/auth/refresh` | manager-session | CONTRACT §1; `connection.go:271-277`, `secure_finance.go:378-382`; `security-exclusions.md` S6, S10. | **major** |
| **C-AUTH-3** | Add typed `Session { access_token, refresh_token, broker_id, login, is_admin, expires_at }`; today `Session.raw` is untyped `Value` (`client.rs:25-30`). | consumes login/refresh response | manager-session | `client.rs:25-30`; CONTRACT §1. | **major** |
| **C-AUTH-4** | Add `session_info()`, `is_connected()`, `session_details()`, `connection_status()` returning typed `SessionInfo`. `connection_status` flagged **scoped data only** (enumeration risk). | `GET /api/v1/manager/auth/me`, `/IsConnected`, `/SessionInfo`, `/ConnectionStatus`, `/Disconnect` | manager-session | CONTRACT §1 (`connection_status` enumeration risk note). | **major** |
| **C-AUTH-5** | **[DENYLIST — do NOT build]** admin login + GET `/Connect`. | `POST /api/v1/manager/manager-admin/auth/login`, `POST /api/v2/admin/login`; `GET /Connect` | — | CONTRACT §1; `security-exclusions.md` §c.2. | **blocker** |

> **Out of scope (backend lacks for manager):** Gateway trader auth (`/api/v2/auth/register|keys|sessions|2fa/*`) is `trader-jwt`; only behind a `trader` feature, not manager-core.

---

## C2. accounts

**Backend evidence:** manager-api inventory (handlers asserted present); gateway `account_mgmt.go`, `metrics.go`, `prop_client.go` (`capabilities.json` `accounts`). CONTRACT §2.
**Current SDK:** `create_trading_account` (GET, partial+**WRONG**), `create_and_deposit` (GET, partial+**WRONG**), `list`, `details` (partial, untyped). All others **none**.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-ACC-1** | Typed `Account`, `AccountDetails`, `AccountSummary`, `AccountLimitStatus`, `AccountMetrics` structs (backed by `accounts` table). Today `list`/`details` return `Value` (`modules.rs:192-200`). | `GET /Accounts`, `/AccountDetails`, `/AccountDetailsMany`, `/AccountsSummary`·`/SummaryGet`·`/SummaryGetAll`, `/AccountLimitStatus`, `/AccountsOnline`, `/Segregated`; `GET /api/v2/account/{login}/metrics` | manager-session / manager | `capabilities.json` `accounts`; CONTRACT §2. | **major** |
| **C-ACC-2** | `create()`/`create_and_deposit()`: migrate GET→POST JSON; **require Idempotency-Key** (C7) — non-idempotent server-side. | `GET /AccountCreate` → POST, `GET /AccountCreateAndDeposit` → POST | manager-session | `capabilities.json` `accounts` ("AccountCreate is GET-based and non-idempotent (auth-security major finding)"); CONTRACT §2. | **major** |
| **C-ACC-3** | Add `get_many`, `summary`, `limit_status`, `online`, `segregated`, `metrics`. | `GET /AccountDetailsMany`, `/AccountsSummary`, `/AccountLimitStatus`, `/AccountsOnline`, `/Segregated`, `/api/v2/account/{login}/metrics` | manager-session / manager | CONTRACT §2. | **major** |
| **C-ACC-4** | **[admin]** `delete(login)` (destructive) + gateway `suspend/activate/readonly` behind `admin`; `close-all` is non-admin per CONTRACT §2. | `GET /AccountDelete`; `POST /api/v2/accounts/{login}/{suspend,activate,readonly}`; `POST /api/v2/accounts/{login}/close-all` | manager-session / manager | CONTRACT §2. | **major** |
| **C-ACC-5** | Gateway account history/audit → `accounts().history()/audit()` (audit is **[admin]**). | `GET /api/v2/accounts/{login}/{history,audit}` | manager | CONTRACT §2. | **major** |

---

## C3. groups

**Backend evidence:** manager-api inventory; tables `groups`, `group_symbols`; mt5-reference maps to `IMTConGroup` (`capabilities.json` `groups`). CONTRACT §3.
**Current SDK:** `list`, `get`, `delete` (partial, untyped); `create_raw`/`update_raw` take **untyped `Value`** (`modules.rs:214-224`). `stats`, `move_accounts` **none**.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-GRP-1** | Replace `create_raw`/`update_raw(Value)` with typed `GroupConfig` request struct (MT5 `IMTConGroup`: margin mode, leverage, commission, currency, symbol perms). Keep raw fallback only via hidden `RawApi`. | `POST /GroupCreate`, `POST /GroupUpdate` | manager-session | `modules.rs:214-224`; CONTRACT §3; mt5-reference `IMTConGroup`. | **major** |
| **C-GRP-2** | Typed `Group`, `GroupStats` response structs. | `GET /GroupList`, `/GroupGet`, `/GroupStats` | manager-session | CONTRACT §3. | **major** |
| **C-GRP-3** | Add `stats()`, `move_accounts()`. | `GET /GroupStats`, `/GroupMoveAccounts` | manager-session | CONTRACT §3. | **major** |
| **C-GRP-4** | `delete()` and `move_accounts()` are mutating GET → migrate to POST/JSON. | `GET /GroupDelete` → POST, `GET /GroupMoveAccounts` → POST | manager-session | CONTRACT §3 notes. | **major** |

---

## C4. group-symbols

(symbol access per group) **Backend evidence:** manager-api inventory; table `group_symbols` (`capabilities.json` `groups`). CONTRACT §3 last row.
**Current SDK:** **none.**

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-GSYM-1** | Add all four methods with typed `GroupSymbolPermission` request/response (trade mode, exec mode, spread, commission per symbol-in-group). | `GET /GroupSymbolList`, `/GroupSymbolSet`, `/GroupSymbolToggle`, `/GroupSymbolDelete` | manager-session | `capabilities.json` `groups` (table `group_symbols`); CONTRACT §3. | **major** |
| **C-GSYM-2** | Migrate the mutating `Set/Toggle/Delete` GETs to POST/JSON. | `GET /GroupSymbol{Set,Toggle,Delete}` → POST | manager-session | CONTRACT §3. | **major** |

---

## C5. symbols

**Backend evidence:** manager-api inventory; tables `symbols, symbol_categories, symbol_mappings, symbol_sessions, swap_rates, spread_schedules`; mt5-reference "Symbol & Market Configuration" (`capabilities.json` `symbols`). CONTRACT §4.
**Current SDK:** `list_for_group`, `all_names`, `get` (partial, untyped, `modules.rs:233-251`). Everything else **none**.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-SYM-1** | Typed `Symbol`, `SymbolParams`, `SymbolCategory`, `SymbolSession`, `SymbolMapping`, `SwapRate` structs (MT5 `IMTConSymbol` semantics). | read endpoints below | manager-session | `capabilities.json` `symbols`; mt5-reference `IMTConSymbol`. | **major** |
| **C-SYM-2** | Add the read methods. | `GET /SymbolsList`, `/SymbolList`, `/SymbolGet`, `/SymbolsParams`, `/SymbolBaseList`, `/SymbolCategoryList`·`/SymbolsByCategory`, `/SymbolGroups`·`/SymbolGroupsForUserGroup`, `/SymbolMappingList`, `/SymbolSessions`, `/SymbolVisibilityList`, `/SwapRateGet`·`/SwapRateList`, `/SessionOverrideList` | manager-session | CONTRACT §4. | **major** |
| **C-SYM-3** | **[admin]** Add config-mutation methods behind `admin`; migrate GET mutations (`Add/Update/Enable/Disable`, `CategoryDelete`, `SwapRateSet`) to POST. | `Symbol{Add,Update,Enable,Disable}` (GET→POST), `POST /SymbolClone`, `SymbolCategory{Create,Update,Delete}`, `POST /SymbolMappingCreate`, `SymbolSession{Get,Set}`, `SessionOverride{Set,Delete}`, `SymbolVisibility{Get,Set}`, `/SwapRateSet`, `/SwapFreeGroup{Set,Delete}`, `SpreadSchedule{List,Create,Delete}` | manager-session | CONTRACT §4. | **major** |
| **C-SYM-4** | `group_execution_set` is non-admin safe per CONTRACT §4 — expose on default surface. | `POST /SymbolGroupExecutionSet` | manager-session | CONTRACT §4. | **major** |

---

## C6. market_data

(incl. WebSocket stream + gateway `/api/v2` market routes) **Backend evidence:** manager-api inventory + gateway `handlers.go, market_ext.go, depth.go, calculators.go`; tables `ticks, candles`; WebSocket `On*` streams confirmed manager-side, `/ws/v2` gateway-side (`capabilities.json` `market_data`). CONTRACT §5, §12.
**Current SDK:** `last_tick`, `candles` (→ `/ChartRequest`), `tick_history` (partial, untyped, `modules.rs:253-298`). No streams, no stat/subscribe/session/holidays/news, no gateway routes.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-MKT-1** | Typed `Tick`, `TickStat`, `Candle`, `ChartBar`, `Holiday`, `NewsItem` structs. | read endpoints below | manager-session | `capabilities.json` `market_data`; CONTRACT §5. | **major** |
| **C-MKT-2** | Add `tick_stat`, `subscribe/unsubscribe` (+ `*Many`), `is_quote_session`, `is_trade_session`, `holidays`, `news`. | `GET /TickLast`, `/TickStat`, `/TickHistory`·`/TickHistoryByTime`, `/ChartRequest`, `/Subscribe`·`/SubscribeMany`·`/Unsubscribe`·`/UnsubscribeMany`, `/IsQuoteSession`·`/IsTradeSession`, `/Holidays`·`/HolidayListExt`, `/News` | manager-session | CONTRACT §5. | **major** |
| **C-MKT-3** | **WebSocket `stream()` API.** Upgrade-only async stream over the `On*` endpoints; typed subscriptions (`stream().on_tick()`, `.on_position_update()`, …) yielding typed events. Token via header, never query. Wrap `/OnRequesUpdate` **exactly as spelled**. | `/OnTick, /OnQuote, /OnPositionUpdate, /OnOrderUpdate, /OnDealUpdate, /OnAccountUpdate, /OnOrderProfit[Interval][Ex], /OnUserUpdate, /OnGroupUpdate, /OnSymbolUpdate, /OnConnectDisconnect, /OnMarketWatch, /OnRequesUpdate, /OnTickStat, /OnAccountMetrics`; gateway `GET /ws/v2` | manager-session / trader-jwt | CONTRACT §5, §15.4 (`/OnRequesUpdate` spelling); `capabilities.json` `market_data`. | **major** |
| **C-MKT-4** | Exclude `GET /TickAdd` (GET-mutation, `exclude`); add `POST /TickAdd` behind **[admin]** only. | `POST /TickAdd` (GET excluded) | manager-session | CONTRACT §5. | **major** |
| **C-MKT-5** | `TickLast` etc. must force `Authorization: Bearer`, never `?id=` (C2). | all market read calls | manager-session | CONTRACT §5; `security-exclusions.md` S2. | **major** |
| **C-MKT-6** | **[trader]** Gateway `/api/v2` quotes/candles/ticks/depth/instruments/calculate behind a non-default `trader` feature. | `GET /api/v2/quotes`, `/quotes/{symbol}`, `/candles/{symbol}`, `/market-data/candles/{symbol}`, `/ticks/{symbol}`, `/depth/{symbol}`, `/instruments`, `/market/status[/{symbol}]`, `POST /api/v2/calculate/{margin,profit}` | trader-jwt | CONTRACT §5, §12. | **major** |

> Currency rates (`/CurrencyRateList` etc.) → see [C14](#c14-currency_fx).

---

## C7. trading

(orders / positions / deals) **Backend evidence:** manager-api inventory; gateway `handlers.go, pending.go, oco.go, position_modify.go, position_history.go`; tables `positions, orders, deals, position_history` (`capabilities.json` `trading`). CONTRACT §6.
**Current SDK:** `send_order`, `close_order`, `modify_order` (all GET, partial+**WRONG** — must migrate to POST), `positions`, `orders` (partial, untyped, `modules.rs:301-346`). `deal_history` currently in `ReportsApi` (`modules.rs:384`). Everything else **none**.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-TRD-1** | Typed `Position`, `Order`, `Deal`, `OrderResult` structs (backed by `positions/orders/deals` tables). Today positions/orders return `Value`. | `GET /Positions`, `/PositionsAll`, `/OpenedOrders`·`/Orders` | manager-session | `capabilities.json` `trading`; CONTRACT §6. | **major** |
| **C-TRD-2** | Migrate `order_send/close/close_all/modify/delete/activate` GET→POST/JSON. Current `send_order`/`close_order`/`modify_order` build query strings — replace with JSON bodies. | `OrderSend, OrderClose, OrderCloseAll, OrderModify, OrderDelete, OrderActivate` (GET→POST) | manager-session | CONTRACT §6 ("Mutating via GET — migrate to POST/JSON"). | **major** |
| **C-TRD-3** | Add `positions_all`, `order_history`, `broker_orders`, `broker_deals`, `deal_history`, `deal_request_by_logins`. | `GET /PositionsAll`, `/OrderHistory`·`/PendingOrderHistory`, `/BrokerOrders`·`/BrokerDeals`, `/DealHistory`·`/DealRequestByLogins` | manager-session | CONTRACT §6. | **major** |
| **C-TRD-4** | Add typed `deal_add/add_batch/update/update_batch/perform/perform_batch/delete_batch` (already POST/JSON server-side). Prefer POST `DealUpdate` over legacy `DealModify`/`ModifyDeal`/`ModifyOrder`. | `Deal{Add,AddBatch,Update,UpdateBatch,Perform,PerformBatch,DeleteBatch}` | manager-session | CONTRACT §6. | **major** |
| **C-TRD-5** | **[admin]** `admin_orders()`; **[dealer]** all dealer-desk ops behind `admin`/`dealer`. | `GET /AdminOrders`; `OrderPriceChange, OrderReject, OrderApprove, DealRollback, DealerQueueList, Position{Flip,PriceChange,VolumeChange,CommentChange,ForceClose,ForceCloseAll}` | manager-session | CONTRACT §6. | **major** |
| **C-TRD-6** | Add `profit_subscribe/unsubscribe`. | `/SubscribeOrderProfit[Interval]`, `POST /SubscribeOrderProfitIntervalPost` | manager-session | CONTRACT §6. | **major** |
| **C-TRD-7** | **exclude** legacy MT4-format. | `GET /PositionsMT4Format`·`/PositionHistoryMT4Format` (`exclude`) | — | CONTRACT §6. | **major** |
| **C-TRD-8** | **[trader]** Gateway order/position/deal routes behind non-default `trader` feature. | `/api/v2/orders\|positions\|deals\|orders/pending\|orders/oco` | trader-jwt | CONTRACT §6, §12. | **major** |

---

## C8. finance_transactions

(secure POST `/api/v1/manager/transactions/*`) **Backend evidence:** manager-api inventory (secure JSON transaction endpoints) + gateway `account_mgmt.go`; tables `transactions, balance_history` (`capabilities.json` `finance_transactions`). CONTRACT §7.
**Current SDK:** **WRONG and DENYLISTED.** `FinanceApi::deposit`→`GET /Deposit`; `withdraw`/`adjust_balance`→`GET /BalanceAdjustment` (`modules.rs:348-381`) = legacy GET money-movement = DENYLIST. Secure POST methods **none**.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-FIN-1** | **Highest priority — current code ships DENYLIST endpoints.** Delete `deposit`/`withdraw`/`adjust_balance` GET implementations and the `BalanceAdjustmentRequest`/`BalanceAction` query path (`types.rs:119-148`). | (remove) `GET /Deposit`, `/BalanceAdjustment` | — | `modules.rs:348-381`, `types.rs:119-148`; `security-exclusions.md` §c.12. | **major** |
| **C-FIN-2** | Re-implement `deposit/withdraw/credit/transfer` with typed `DepositRequest`/`WithdrawRequest`/`CreditRequest`/`TransferRequest` JSON bodies and typed `TransactionResult` response. | `POST /api/v1/manager/transactions/{deposit,withdraw,credit,transfer}` | manager-session | CONTRACT §7; `capabilities.json` `finance_transactions`. | **major** |
| **C-FIN-3** | **Mandatory Idempotency-Key** on all four (C7). | `POST /api/v1/manager/transactions/*` | manager-session | CONTRACT §7 ("Idempotency-Key required"); `capabilities.json` ("No idempotency key server-side"); `security-exclusions.md` S8. | **major** |
| **C-FIN-4** | Add `bulk_op_status()` (read-only); `tax_withhold()` behind **[admin]**. | `GET /BulkOperationStatus`; `GET /TaxWithhold` **[admin]** | manager-session | CONTRACT §7. | **major** |
| **C-FIN-5** | **[DENYLIST — do NOT build]** legacy GET money-movement family. | `GET /Deposit, /BalanceAdjustment, /TransferFunds, /BulkDeposit, /BulkCredit, /BulkWithdraw, /DividendPay, /CommissionCharge, /CorrectionApply` | — | CONTRACT §7; `security-exclusions.md` §c.12. | **major** |

> **Note:** Payments/bonuses/IB/prop/copy/PAMM/MAM finance-adjacent modules are out of this Core section's scope — see [Plugin Module Fixes](#3-plugin-module-fixes). PAMM/MAM/KYC manager-only status is recorded there; trader-side is absent in the backend.

---

## C9. reports_analytics

**Backend evidence:** manager-api inventory (12 `Daily*` variants, 13 `Analytics*`, execution/compliance reports); gateway `admin.go` stats; tables `daily_reports, trade_journal, execution_reports` (`capabilities.json` `reports_analytics`). CONTRACT §8.
**Current SDK:** `daily_for_login` (→`/DailyRequest`), `daily_for_group` (→`/DailyRequestByGroup`), `deal_history` (partial, untyped, `modules.rs:383-418`). `deal_history` belongs in TradingApi (C-TRD-3). Everything else **none**.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-RPT-1** | Typed `DailyReport`, `TradeJournalEntry`, `AnalyticsResult` (per-variant), `BrokerPnL`, `ExecutionReport` structs. | report endpoints below | manager-session | `capabilities.json` `reports_analytics`; CONTRACT §8. | **major** |
| **C-RPT-2** | Add `daily_by_logins`, the `*Ex`/`*Light` variants, `trade_journal`, the 13 `analytics_*`, `broker_pnl`, `export`, execution/best-execution reports, transaction reports, `admin_stats`. | `GET /DailyRequest[Ex]`, `/DailyRequestByGroup[Ex]`, `/DailyRequestByLogins[Ex]`, `/DailyRequestLight[...]` (12 variants); `/TradeJournal`; `/Analytics{Retention,Volume,Deposits,PnL,TopTraders,WorstTraders,SymbolStats,GroupStats,CLV,ChurnPrediction,TradingPatterns,RevenueForecast,MarginUtilization}`; `/BrokerPnL`; `/ReportExport`; `/ExecutionReport[List,Get,ByLP]`·`/ExecutionSummaryByLP`·`/BestExecutionReport`; `/TransactionReportDaily`·`/TransactionReportGenerate`; `GET /api/v2/admin/stats` | manager-session / manager | CONTRACT §8. | **major** |
| **C-RPT-3** | **[admin]** `audit_export()` behind `admin`. | `GET /AuditExport` | manager-session | CONTRACT §8. | **major** |
| **C-RPT-4** | Move `deal_history` out of `ReportsApi` into `TradingApi` (C-TRD-3). | (re-home) `/DealHistory` | manager-session | `modules.rs:383-418`; CONTRACT §6, §8. | **minor** |
| **C-RPT-5** | **UNVERIFIED gate.** Long-tail `/Analytics*` are single-reader doc claims: add `// UNVERIFIED: confirm handler at integration` + an integration smoke-test before GA. Build the methods, but flag. | `/Analytics*` | manager-session | CONTRACT §15.3. | **major** |

> **Compliance exports** (`/KYCReport, /TradeReportEMIR, /TradeReportMiFID, /ClientMoneyReconciliation`) are manager-side regulatory reports (CONTRACT §8) — wrappable here or in the compliance/plugin section; manager-only.

---

## C10. risk_exposure

**Backend evidence:** plugin-reality CONFIRMED; migration `022_risk.sql`; manager `handlers/risk.go` (RiskLimitList, RiskLimitCreate/Update, RiskEventList, ExposureList, SuspiciousPatternList); gateway `admin.go`; tables `risk_limits, risk_events, suspicious_patterns` (`capabilities.json` `risk_exposure`). CONTRACT §9.
**Current SDK:** **none.**

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-RSK-1** | Add `RiskApi` module + accessor `client.risk()`. | (module wiring) | manager-session | `capabilities.json` `risk_exposure`; CONTRACT §9. | **major** |
| **C-RSK-2** | Typed `RiskLimit`, `RiskEvent`, `ExposureBook`, `SuspiciousPattern` structs; typed create/update requests. | read/mutate endpoints below | manager-session | migration `022_risk.sql`; `handlers/risk.go`. | **major** |
| **C-RSK-3** | Add all read + ack methods; migrate `RiskLimitDelete` GET→POST. | `GET /RiskLimitList`; `POST /RiskLimitCreate`·`/RiskLimitUpdate`; `GET /RiskLimitDelete`→POST; `GET /RiskEventList`, `/RiskEventAck`·`/RiskEventAckAll`, `/ExposureBook`, `/ExposureByGroup`·`/ExposureByAccount`, `/SuspiciousList`·`/SuspiciousReview`·`/SuspiciousStats`, `/ToxicFlowReport` | manager-session | CONTRACT §9. | **major** |
| **C-RSK-4** | **[admin]** gateway admin risk behind `admin` (`manager` auth, `admin.go`). | `GET /api/v2/admin/{stats,positions,exposure,top-accounts}`, `/admin/deals/summary`, `POST /admin/close-all`; `GET /api/v2/admin/exposure` | manager | `admin.go`; CONTRACT §9. | **major** |

---

## C11. account_controls

**Backend evidence:** manager-api inventory; tables `account_restrictions, leverage_schedules, dynamic_leverage, access_restrictions, connection_throttles` (`capabilities.json` `account_controls`). CONTRACT §9.
**Current SDK:** **none.**

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-AC-1** | Add `AccountControlsApi` + accessor `client.account_controls()`. | (module wiring) | manager-session | `capabilities.json` `account_controls`; CONTRACT §9. | **major** |
| **C-AC-2** | Typed `AccountRestriction`, `LeverageSchedule`, `AccessRestriction`, `ConnectionThrottle` structs. | endpoints below | manager-session | `capabilities.json` `account_controls`. | **major** |
| **C-AC-3** | Default surface: `restrict_set/get/clear/list` + the `*List` reads (safe). | `/AccountRestrict{Set,Get,Clear,List}`; `/LeverageScheduleList`; `/DynamicLeverageList` | manager-session | CONTRACT §9. | **major** |
| **C-AC-4** | **[admin]** `spread_set/execution_set/book_set` (A/B-book & markup) and all `Create/Delete` mutations behind `admin`. | `/AccountSpreadSet`, `/AccountExecutionSet`, `/AccountBookSet`; `/LeverageSchedule{Create,Delete}`; `/DynamicLeverage{Create,Delete}`; `/AccessRestriction{List,Create,Delete}`; `/ConnectionThrottle{List,Create,Delete}` | manager-session | CONTRACT §9 ("A/B-book & markup — admin-only"). | **major** |

---

## C12. routing_lp (admin-only)

> **Entire domain is `admin-only` at minimum; several rows are DENYLIST.** Wrap NOTHING on the default surface; expose only behind an explicit **[lp-admin]** feature, never the central-LP/credential paths.

**Backend evidence:** plugin-reality CONFIRMED; migrations `031_gateway_routing.sql, 084_group_lp_routing.sql, 086_group_routing_source_of_truth.sql`; manager `handlers/routing.go` (GroupLPRoute*, GroupRouting*, GroupRoutingOverviewList); tables `lp_dispatch_settings, group_lp_routes, lp_gateways, group_routing_settings` (`capabilities.json` `routing_lp`). CONTRACT §10.
**Current SDK:** **none.**

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-LP-1** | **[lp-admin]** Add `RoutingApi` behind a dedicated `lp-admin` Cargo feature (stricter than `admin`); typed `RouteConfig`, `GroupRouting`, `GroupLPRoute`, `HiddenMarkup`, `LPConfig`, `RequoteConfig` structs. | `/RouteConfig{List,Create,Update,Delete}`; `/GroupRouting{List,Get,OverviewList,Set,Enable}`; `/GroupLPRoute{List,Create,Update,Delete,Get}`; `/LPDispatchDelay{Get,Set}`; `/LPConfig{List,Get,Update,Enable,Disable}`; `/RequoteConfig{List,Get,Create,Update,Set,Delete}` | manager-session | migrations `031/084/086`; `handlers/routing.go`; CONTRACT §10. | **major** |
| **C-LP-2** | All methods gated; `HiddenMarkup` flagged sensitive (B-book markup). | `/HiddenMarkup{List,Set,Delete}` | manager-session | CONTRACT §10. | **major** |
| **C-LP-3** | **[DENYLIST — do NOT build]** central-LP + internal LP/FIX bridge admin. | `/CentralLPConfig{Get,Set,Connect}`; all `/api/v1/manager/gateway/lp/*`, `/api/v1/gateway/lp/*` | — | CONTRACT §10; `security-exclusions.md` §c.3-4. | **major** |

---

## C13. users_managers_roles

**Backend evidence:** plugin-reality CONFIRMED; migration `023_manager_perms.sql`; manager handlers UserDetails/UserUpdate/UserPasswordChange/UserArchive/UserRestore/ManagerRoleList/ManagerPermissionList; gateway `user_mgmt.go`; tables `manager_accounts, manager_roles, manager_permissions, manager_role_permissions, manager_account_permissions` (`capabilities.json` `users_managers_roles`). CONTRACT §11.
**Current SDK:** **none.**

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-USR-1** | Add `UsersApi` (`client.users()`) and `ManagersApi` (`client.managers()`); typed `UserDetails`, `ManagerRole`, `Manager` structs. | (module wiring) | manager-session | migration `023_manager_perms.sql`; CONTRACT §11. | **major** |
| **C-USR-2** | `users().update()` migrate GET→POST; `password_change()` use **POST** `/UserPasswordChange` only (exclude the GET variant). | `GET /UserUpdate`→POST; `POST /UserPasswordChange` | manager-session | CONTRACT §11. | **major** |
| **C-USR-3** | Add `get`/`get_many`, `groups`, `archive`, `restore`. | `GET /UserDetails`·`/UserDetailsMany`, `/UserGroups`, `/UserArchive`·`/UserRestore` | manager-session | CONTRACT §11. | **major** |
| **C-USR-4** | **[admin]** Manager-role and manager-account CRUD + gateway admin-user CRUD behind `admin`. | `/ManagerRole{Defaults,List,Create,Update,Delete}`; `/Manager{List,Get,Create,Update,Delete,ActivityLog,Online}`; `/api/v2/admin/users` CRUD + `{reset-password,regenerate-key}` | manager-session / manager | CONTRACT §11. | **major** |
| **C-USR-5** | **[DENYLIST — do NOT build]** password oracle + admin-user mgmt. | `/UserPasswordCheck`; `/Admin{List,Get,Create,Update,Disable,PasswordChange}` | — | CONTRACT §11; `security-exclusions.md` §c.7-8. | **major** |

---

## C14. currency_fx

**Backend evidence:** manager-api inventory; table `currency_rates` (`capabilities.json` `currency_fx`). CONTRACT §5, §7.
**Current SDK:** **none.**

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **C-FX-1** | Add `CurrencyApi` (`client.fx()`); typed `CurrencyRate`, `ConversionResult` structs. | (module wiring) | manager-session | `capabilities.json` `currency_fx` (table `currency_rates`). | **major** |
| **C-FX-2** | Default surface: `rates`, `convert`, `margin_convert` (read/compute, safe). | `GET /CurrencyRateList`, `/CurrencyConvert`, `/MarginCurrencyConvert` | manager-session | CONTRACT §5, §7. | **major** |
| **C-FX-3** | **[admin]** `rate_set` (migrate GET→POST) and `rate_bulk_set` behind `admin`. | `GET /CurrencyRateSet`→POST; `POST /CurrencyRateBulkSet` | manager-session | CONTRACT §7, §5. | **major** |

---

## Core: module wiring summary

New accessors on `Rtx5Client` (currently only `auth, accounts, groups, symbols, market_data, trading, finance, reports, raw`): add `risk()`, `account_controls()`, `users()`, `managers()`, `fx()`, `routing()` (**[lp-admin]**), plus a `stream()` WebSocket entry. Re-point `finance()` off DENYLIST GETs (C-FIN-*). Hide `raw()` (C8). Convert all return types from `serde_json::Value` to domain structs in `types.rs` (C3).

---

# 3. Plugin Module Fixes

Plugin surface + exclusion guards. **Current SDK baseline:** modules = `auth, accounts, groups, symbols, market_data, trading, finance, reports, raw` (`lib.rs:13-16`). **No plugin module exists yet.** Plugin modules are **additive** new `*Api` structs in `modules.rs` + accessor methods on `Rtx5Client` + typed structs in `types.rs`, all behind the same typed-response and `Authorization: Bearer` fixes the core modules need.

**Cross-cutting fix applying to EVERY plugin item below** (do not repeat per row): replace `Result<Value>` with a typed response struct; route all calls through `Authorization: Bearer` (S2), never `?id=`; flag any wrapped **mutating GET** `// migrate-to-POST` (GET-vs-POST is a backend defect the SDK cannot flip unilaterally — see [Appendix](#5-appendix--backend-issues-to-flag-to-the-backend-team)); assert `broker_id` scoping on every authed call (S5). Only manager-side methods ship in the default Manager SDK; trader/gateway methods ship **only behind a `trader` feature flag** (listed so the surface is complete, but not in the default build).

## P-group A: CONFIRMED plugin modules

Each module is `status:"confirmed"` in `capabilities.json`.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **P1** | **`copy_trading()` — NEW module [mgr + gw-trader].** Add `CopyMasterApi`/`CopyFollowerApi`; typed `CopyMaster`, `CopyMasterCreateRequest`, `CopyFollower`, `CopyStats`, `CopyTradeLogEntry`, `CopyLeaderboardRow`. State-change GETs (`CopyMasterDelete`, `CopyFollower{Pause,Resume,Stop,Update}`) flagged `// migrate-to-POST`. Trader methods `#[cfg(feature="trader")]` only. | [mgr] `GET /CopyMasterList`·`/CopyMasterGet`; `POST /CopyMasterCreate`·`/CopyMasterUpdate`; `GET /CopyMasterDelete`; `GET /CopyFollowerList`; `POST /CopyFollowerAdd`; `GET /CopyFollower{Pause,Resume,Stop,Update}`; `GET /CopyStats`·`/CopyTradeLog`·`/CopyLeaderboard`. [gw-trader] `GET /api/v2/copy/masters`; `POST /api/v2/copy/follow` | manager-session / trader-jwt | `capabilities.json` copy_trading (migration `024_copy_trading.sql`; manager `CopyMaster*/CopyFollower*`; gateway `handlers/copy_client.go`); CONTRACT §7 `copy_trading().*`. | **major** |
| **P2** | **`ib()` — NEW module [mgr]** (trader surface minimal). Add `IbApi`; typed `IbAccount`, `IbClientLink`, `IbCommissionPlan`, `IbCommission`, `IbTreeNode` (recursive). `delete`, `link/unlink`, `commission_pay` flagged `// migrate-to-POST`. `my_referral()` `#[cfg(feature="trader")]` only. | [mgr] `GET /IBList`·`/IBGet`; `POST /IBCreate`·`/IBUpdate`; `GET /IBDelete`; `GET /IBLinkClient`·`/IBUnlinkClient`; `GET /IBClientList`·`/IBClientListAll`; `POST /IBPlanCreate`; `GET /IBPlanList`; `GET /IBCommissions`·`/IBCommissionPay`; `GET /IBStats`·`/IBTree`. [gw-trader] `GET /api/v2/ib/my-referral` | manager-session / trader-jwt | `capabilities.json` ib_referral (migration `018_ib.sql`; manager `handlers/ib.go`; gateway `prop_client.go GetMyReferral`); CONTRACT §7 `ib().*`. | **major** |
| **P3** | **`prop()` — NEW module [mgr + gw-trader].** Add `PropApi`; typed `PropChallenge`, `PropAccount`, `PropStats`, `PropPayout`. `fail/reset`, payout `approve/reject` (admin-gated) flagged `// migrate-to-POST`. Trader methods `#[cfg(feature="trader")]` only. | [mgr] `GET /PropChallengeList`·`/PropChallengeGet`; `POST /PropChallengeCreate`·`/PropChallengeUpdate`; `GET /PropChallengeDelete`; `GET /PropAccountList`·`/PropAccountGet`·`/PropAccountGetByLogin`; `POST /PropAccountEnroll`; `GET /PropAccountFail`·`/PropAccountReset`; `GET /PropAccountStats`·`/PropStats`; `GET /PropPayoutList`; `POST /PropPayoutRequest`; `GET /PropPayout{Approve,Reject}`. [gw-trader] `GET /api/v2/prop/challenges`·`/api/v2/prop/my-accounts` | manager-session / trader-jwt | `capabilities.json` prop_firm (migration `019_prop.sql`; gateway `handlers/prop_client.go`; manager `handlers/prop.go`); CONTRACT §7 `prop().*`. | **major** |
| **P4** | **`bonus()` — NEW module [mgr + gw-trader].** Add `BonusApi`; typed `BonusPlan`, `BonusAwardRequest`, `AccountBonus`, `BonusProgress`. `award/cancel` and bulk ops flagged `// migrate-to-POST`; `bulk_award/expired_process` carry **mandatory `Idempotency-Key`** (bulk financial, S8). Trader methods `#[cfg(feature="trader")]` only. **Ships as a dedicated module** (CONTRACT §7 lists `/Bonus*` under `finance()`, but the bonus plugin confirms them independently). | [mgr] `GET /BonusPlanList`; `POST /BonusPlanCreate`; (Update/Delete per CONTRACT); `GET /BonusAward`·`/BonusCancel`; `GET /BonusList`·`/BonusListAll`·`/BonusProgress`; `GET /BonusBulkAward`·`/BonusExpiredProcess`. [gw-trader] `GET /api/v2/bonuses`·`/api/v2/bonuses/{id}` | manager-session / trader-jwt | `capabilities.json` bonus (migration `020_bonus.sql`; gateway `prop_client.go GetMyBonuses,GetBonus`; manager `handlers/bonus.go`); CONTRACT §7 `finance().bonuses_*()`. | **major** |
| **P5** | **`payments()` — NEW module [mgr + gw-trader].** Add `PaymentsApi`; typed `PaymentMethod`, `PaymentRequest`, `WithdrawalRequest`, `PaymentTxn`, `Chargeback`, `ReconciliationEntry`. Approve/reject/hold state changes flagged `// migrate-to-POST` + idempotency (financial). `submit_withdrawal/list_withdrawals` `#[cfg(feature="trader")]` only. | [mgr] `GET /PaymentMethodList`; `POST /PaymentMethodCreate`; (Update/Delete per CONTRACT); `GET /DepositRequest{List,Create,Approve,Reject}`; `GET /WithdrawalRequest{List,Create,Approve,Reject,Hold}`; `GET /TransactionHistoryList`; `GET /ChargebackList`; `POST /ChargebackCreate`; `GET /ChargebackResolve`; `GET /ReconciliationList`; `POST /ReconciliationMatch`. [gw-trader] `POST /api/v2/account/{login}/withdrawal-request` | manager-session / trader-jwt | `capabilities.json` payments (migration `030_payments.sql`; manager `handlers/payments.go`; gateway `handlers/withdrawal_flow.go`); CONTRACT §7 payment rows. | **major** |
| **P6** | **`webhooks()` — NEW module [gw-trader]** (gateway-only, entire module `#[cfg(feature="trader")]`). Add `WebhooksApi`; typed `Webhook`, `CreateWebhookRequest`, `WebhookTestResult`, `TradingViewSetupResponse` (returns URL+token). **EXCLUDE** inbound `POST /api/v2/webhooks/tradingview` — do NOT generate (DENYLIST §c.13, inbound private webhook). | [gw-trader] `GET\|POST /api/v2/webhooks`; `DELETE /api/v2/webhooks/{id}`; `POST /api/v2/webhooks/{id}/test`; `POST /api/v2/webhooks/tradingview/setup` | trader-jwt | `capabilities.json` webhooks (migration `028_watchlist_notifications_webhooks.sql`; gateway `handlers/webhooks.go`); CONTRACT §12 webhook rows; `security-exclusions.md` §c.13. | **major** |
| **P7** | **`notifications()` — NEW module [mgr + gw-trader].** Add `NotificationsApi`; typed `NotificationSendRequest`, `Announcement`, `Notification`. `send` flagged `// migrate-to-POST`. Trader list/read/delete `#[cfg(feature="trader")]` only. | [mgr] `GET /NotificationSend`; `GET /AnnouncementList`. [gw-trader] `GET /api/v2/notifications`; `POST /api/v2/notifications/{id}/read`·`/read-all`; `DELETE /api/v2/notifications/{id}` | manager-session / trader-jwt | `capabilities.json` notifications (migration `028`; gateway `handlers/notifications.go`; manager messaging/announcement inventory); CONTRACT §12 `notify()`/`messaging().announcements_*()`. | **major** |
| **P8** | **`support()` — NEW module [gw-trader]** (gateway-only, fully `#[cfg(feature="trader")]`). Add `SupportApi`; typed `SupportTicket`, `SupportMessage`. Manager-side complaint handling is the separate `/Complaint{List,Create,Update,Resolve}` family (CONTRACT §8) — not part of this module. | [gw-trader] `POST /api/v2/support/tickets`; `GET /api/v2/support/tickets`·`/api/v2/support/tickets/{id}`; `POST /api/v2/support/tickets/{id}/reply` | trader-jwt | `capabilities.json` support_tickets (migration `047_tickets_contests_profiles.sql`; gateway `handlers/support.go`). | **major** |
| **P9** | **`contests()` / `profiles()` — NEW module [gw-trader / gw-public].** Add `ContestsApi` `#[cfg(feature="trader")]`; typed `Contest`, `ContestLeaderboardRow`, `TraderProfile`. `profiles().get(login)` is a public route but still needs base TLS/Bearer plumbing. **No dedicated manager CRUD inventoried** — gateway/trader-facing only; do NOT invent create/update methods. | [gw-trader] `GET /api/v2/contests`; `POST /api/v2/contests/{id}/enroll`; `GET /api/v2/contests/{id}/leaderboard`. [gw-public] `GET /api/v2/traders/{login}/profile` | trader-jwt / public | `capabilities.json` contests_profiles (migration `047_tickets_contests_profiles.sql`; gateway `handlers/contests.go`; `trader_profiles` table). | **major** |
| **P10** | **`messaging()` — NEW module [mgr] (UNVERIFIED — smoke-test before GA).** Add `MessagingApi`; typed `MailSendRequest`, `EmailTemplate`, `EmailCampaign`, `AutoNotificationRule`, `MessageCenterEntry`. Mutating GETs (`MailSend*`, `SMSSend`, `MessengerSend`, auto-rules, message-center) `// migrate-to-POST`. **Mandatory pre-GA:** annotate every method `// UNVERIFIED: confirm handler at integration` + integration smoke-test; do NOT ship live in default build until smoke-test passes. | [mgr] `GET /MailSend`·`/MailSendBulk`·`/MailList`; `GET /EmailTemplateList`; `POST /EmailTemplate{Create,Update,Test}`; `POST /PushNotificationSend[Bulk]`; `GET /SMSSend`·`/MessengerSend`; `GET /EmailCampaign{List,Create,Send,Stats}`; `GET /AutoNotificationRule{List,Create,Update,Delete}`; `GET /MessageCenter{List,Send,MarkRead}` | manager-session | `capabilities.json` messaging_campaigns (manager-api inventory; tables `email_templates, email_campaigns, sms_templates, message_center, auto_notification_rules`; flagged UNVERIFIED single-reader); CONTRACT §15.3. | **major** |

## P-group B: PARTIAL modules — manager-side only

Trader-side is absent in the backend ⇒ out of scope.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **P11** | **`pamm()` — NEW module [mgr]** (manager surface only). Add `PammApi`; typed `PammFund`, `PammInvestor`, `PammPerformanceReport`, `PammFeeEntry`. delete/close/remove/withdraw flagged `// migrate-to-POST`; `fee_charge` financial ⇒ idempotency + `// migrate-to-POST`. **Trader-side PAMM OUT OF SCOPE — do not build:** ship a single typed stub `pamm().trader_*()` → `Rtx5Error::Unsupported("trader PAMM not implemented in backend")`; no live call. | [mgr] `GET /PAMMFundList`·`/PAMMFundGet`; `POST /PAMMFundCreate`·`/PAMMFundUpdate`; `GET /PAMMFundDelete`·`/PAMMFundClose`; `GET /PAMMInvestorList`·`/PAMMInvestorReport`; `POST /PAMMInvestorAdd`; `GET /PAMMInvestorRemove`·`/PAMMInvestorWithdraw`; `GET /PAMMStats`·`/PAMMPerformanceReport`·`/PAMMPerformanceFeeCalc`·`/PAMMPerformanceFeeCharge`·`/PAMMFeeHistoryList` | manager-session | `capabilities.json` pamm `status:"partial"` (migration `032_pamm_mam.sql`; `RTX5-Manager-Admin-Backend handlers/pamm_mam.go` in `main.go`; evidence "NO trader-facing /api/v2/pamm/* routes in gateway"); CONTRACT §7 `pamm().*` PARTIAL. | **major** |
| **P12** | **`mam()` — NEW module [mgr]** (manager surface only). Add `MamApi`; typed `MamAllocation`, `MamAllocationRequest`. `allocation_delete` `// migrate-to-POST`. **Trader-side MAM OUT OF SCOPE — do not build; no trader stub call.** | [mgr] `GET /MAMAllocationList`; `POST /MAMAllocationCreate`·`/MAMAllocationSet`; `GET /MAMAllocationDelete` | manager-session | `capabilities.json` mam `status:"partial"` (migration `032_pamm_mam.sql`; manager `MAMAllocation*` in `main.go`; evidence "NO trader-facing API in gateway"); CONTRACT §7 `mam().*` PARTIAL. | **major** |
| **P13** | **`kyc()` / `aml()` — NEW module [mgr]** (manager surface only). Add `KycApi`/`AmlApi`; typed `KycDocument`, `KycAccountStatus`, `KycLevel`, `KycReport`, `AmlAlert`, `AmlScreenResult`, `PepScreenResult`. approve/reject/review flagged `// migrate-to-POST`. **Trader-side KYC OUT OF SCOPE — do not build:** typed stub for any trader KYC ⇒ `Rtx5Error::Unsupported`; no live call. | [mgr] `GET /KYCDocumentList`·`/KYCDocumentGet`; `POST /KYCDocumentUpload`; `GET /KYCDocument{Approve,Reject}`; `GET /KYCStatusGet` (Set per CONTRACT); `GET /KYCLevel{List,Create,Update,Delete}`; `GET /KYCReport`; `GET /AMLAlertList`·`/AMLAlertReview`; `GET /AMLScreenTransaction`·`/PEPScreenCheck` | manager-session | `capabilities.json` kyc_aml_compliance `status:"partial"` (migration `029_kyc_aml.sql`; manager `handlers/kyc.go`; evidence "NO trader-facing KYC upload/status API in gateway"); CONTRACT §8 compliance surface, §15.2. | **major** |

## P-group C: plugins_lifecycle

List/Toggle admin-only; Install/Uninstall DENYLIST. **Evidence:** `capabilities.json` plugins_lifecycle `status:"partial"` (manager-api inventory `Plugin{List,Install,Toggle,Uninstall}`, table `plugins`); CONTRACT §13 `/Plugin*`; `security-exclusions.md` §c.11.

| ID | Fix | Backend endpoint(s) | Auth | Evidence | Severity |
|---|---|---|---|---|---|
| **P14** | **`plugins()` — NEW module [mgr, admin].** Add `PluginsApi` behind `#[cfg(feature="admin")]` only (not in default surface); typed `Plugin`, `PluginToggleRequest`. `toggle` `// migrate-to-POST`. | [mgr, admin] `GET /PluginList`; `GET /PluginToggle` | manager-session | `capabilities.json` plugins_lifecycle; CONTRACT §13; `security-exclusions.md` §c.11. | **major** |
| **P15** | **[DENYLIST — do NOT build]** plugin install/uninstall (broker-internal extensibility). | `POST /PluginInstall`; `GET /PluginUninstall` | — | `security-exclusions.md` §c.11; CONTRACT §13. | **major** |

---

# 4. DENYLIST — endpoints the SDK must NEVER surface

Source: `security-exclusions.md` §(c). Each row is an **"exclude" fix**: ensure no SDK method, no `RawApi` convenience, and no example references it. Add a compile-time/test guard (a `denylist` unit test asserting these paths are not present in any generated route table).

| # | Endpoints to EXCLUDE | Exclusion fix |
|---|---|---|
| c.1 | SuperAdmin provisioning: `POST /internal/provision/manager`, `GET\|POST /internal/provision/central-lp-credentials`; all `superadmin.go` (broker/license/user provisioning) | Never generate. Reinforced by standing memory (no SuperAdmin scope). |
| c.2 | Admin login: `POST /api/v1/manager/manager-admin/auth/login`, `POST /api/v2/admin/login` | Auth module must expose **only** `POST /Connect`; never an admin-login method (bypasses tenant isolation). |
| c.3 | Central-LP: `/CentralLPConfig{Get,Set,Connect}` | Excluded even from `lp-admin` feature. |
| c.4 | Internal LP/FIX bridge admin: all `/api/v1/manager/gateway/lp/*`, `/api/v1/gateway/lp/*` | Never generate any `routing()` method on these paths. |
| c.5 | License/provision: `POST /api/v1/manager/admin/broker/license` | Never generate. |
| c.6 | Cross-broker / tenant-isolation bypass: any path querying users/accounts without `broker_id` filter | Enforce S5 `broker_id` assertion; mark `RawApi` `#[doc(hidden)]`. |
| c.7 | Admin-user mgmt: `/Admin{List,Get,Create,Update,Disable,PasswordChange}` | Never generate (distinct from `managers()` which is admin-feature-gated). |
| c.8 | Credential vault & password oracle: `manager_credentials_vault` reveal endpoints, `/UserPasswordCheck` | Never generate; no plaintext-password read method. |
| c.9 | Raw manager journal/audit query endpoints | Use only sanctioned admin-gated `/AuditExport`; do not wrap raw `ManagerJournal` queries. |
| c.10 | Platform introspection: `/MemoryUsage`, `/StartTimeUtc`; `platform_config.go`/`symbol_config.go` security-policy controls | Never generate (enumeration risk). |
| c.11 | Plugin install/uninstall: `POST /PluginInstall`, `GET /PluginUninstall` | Excluded (see P15). |
| c.12 | Legacy GET money-movement: `/Deposit`,`/BalanceAdjustment`,`/TransferFunds`,`/BulkDeposit`,`/BulkCredit`,`/BulkWithdraw`,`/DividendPay`,`/CommissionCharge`,`/CorrectionApply` | **EXISTING BUG:** current `finance().deposit()`→`/Deposit` (`modules.rs:352`) and `finance().adjust_balance()`→`/BalanceAdjustment` (`modules.rs:363`) **call DENYLIST endpoints**. Fix = delete these and re-point finance core to `POST /api/v1/manager/transactions/*` (see C-FIN-*; F12). |
| c.13 | Inbound TradingView webhook: `POST /api/v2/webhooks/tradingview` | Excluded from `webhooks()` (see P6). |
| c.14 | `RawApi.get()` / `RawApi.post_json()` | Mark `#[doc(hidden)]`, feature-gate to test-only, exclude from public crate surface (currently public at `modules.rs:420-433`). See F11 / C8. |

---

# 5. Appendix — Backend issues to flag to the backend team

These are **server-side defects** the SDK can only *mitigate*, not fix. Keep separate from the SDK fix list above. Escalate to the broker backend team.

- **S4 — Plaintext API keys.** `auth.go ~928`: API keys `rtx5_ak_<hex>` stored **unhashed**, returned in `/Register` (`security-exclusions.md` §S4). Server must hash at rest. SDK only mitigates (env-only key load, gate trader-key module behind the fix).
- **S6 — Refresh token non-rotation.** `POST /api/v1/manager/auth/refresh` issues a new pair but does **not** delete the old `refresh:<token>` (replayable 24h) (§S6). Server must delete the old refresh key. SDK only mitigates (single-flight, re-auth on 401 — F8 / C9).
- **No server-side idempotency dedup.** `/AccountCreate`, `/AccountCreateAndDeposit`, deposit/withdraw/credit/transfer, and the bulk bonus/payment mutations have **no server idempotency key** (§S8). SDK auto-generates `Idempotency-Key` (F9 / C7), but **server must implement Redis dedup** to actually prevent duplicates.
- **GET-based mutations.** Many confirmed plugin mutations are still **GET** (`/CopyMasterDelete`, `/BonusAward`, `/PropAccountFail`, `/PAMMFundClose`, `/MAMAllocationDelete`, `/PluginToggle`, etc.). Server should migrate these to POST/JSON; the SDK flags each `// migrate-to-POST` but cannot change the HTTP verb the backend requires.
