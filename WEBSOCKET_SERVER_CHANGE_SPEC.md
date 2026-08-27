# RTX5 secure WebSocket server change specification

## Gate

This is the minimum server contract required before `rtx5-sdk` may implement
positions, deals, account, or tick WebSockets. Prefer a versioned
`/manager/ws/v1` protocol. If strict v1 replacements keep the four `/On*`
paths, they must meet the same contract. Current status is `blocked-contract`.

This specification and the repository's
[v1 JSON Schemas and fixtures](contracts/websocket/v1/README.md) are acceptance
inputs, not evidence that the server implements the contract or that the Rust
SDK ships a WebSocket runtime. Runtime support remains blocked until security
review and a deployed Achiever canary pass.

## 1. Exact cookie contract

Add:

- `POST /api/v1/manager/auth/cookie/login`
- `POST /api/v1/manager/auth/cookie/refresh`
- `POST /api/v1/manager/auth/cookie/logout`

Every response sets `Cache-Control: no-store` and `Pragma: no-cache`. No access
token, refresh token, or cookie value appears in a response body, URL, redirect,
log, error, metric, trace, or Debug output.

Successful login issues:

| Name | Value | Attributes |
|---|---|---|
| `__Host-rtx5_manager_access` | opaque access token | `Secure; HttpOnly; SameSite=Strict; Path=/`; omit `Domain`; `Expires`/`Max-Age` no longer than `AccessTokenTTL` |
| `__Host-rtx5_manager_refresh` | opaque refresh token | `Secure; HttpOnly; SameSite=Strict; Path=/`; omit `Domain`; `Expires`/`Max-Age` no longer than `RefreshTokenTTL` |

Login validates credentials, license, broker, and manager policy before creating
both records. Refresh reads only `__Host-rtx5_manager_refresh`, atomically
rotates and invalidates the old pair, overwrites both cookies, and returns no
secret. Reuse of an old refresh cookie fails. Logout atomically revokes both
records and clears both cookies with the same attributes plus `Max-Age=0` and a
past expiry; it is idempotent. Failed operations must not leave a partial usable
pair. Add these explicit routes rather than silently changing legacy JSON login.

## 2. Cookie-only upgrade and Origin

The v1 upgrade pipeline must:

1. require a valid `Origin` and compare normalized scheme, host, and effective
   port with exact entries in `RTX5_WS_ALLOWED_ORIGINS`;
2. reject missing, `null`, wildcard, HTTP, or unlisted Origins with HTTP `403`
   before session lookup;
3. read only `__Host-rtx5_manager_access`, validate expiry/revocation/license
   and the full session, then store that principal in request context;
4. have the upgrade helper consume that context exactly once.

Missing, duplicate, malformed, expired, or revoked cookies return HTTP `401`
before upgrade. Never read `id`, `token`, a password, or any credential from a
query parameter. Never log a token prefix. CORS is not an Origin defense, and
the allowlist must not trust the client-controlled `Host` header.

New v1 routes are cookie-only. If legacy `/On*?id=` support is temporarily
required, isolate it behind an explicit compatibility flag that is off by
default in production and has a removal date. No request may authenticate as A
in middleware and upgrade as B. The safe SDK never uses legacy query auth.

## 3. Subscription and tenancy contract

- Position, deal, and account subscriptions require exactly one positive
  `account_login`.
- Tick subscriptions require 1-100 unique normalized symbols. Publish the
  normalization grammar and reject invalid or duplicate-after-normalization
  input.
- Resolve each account and require its `broker_id` to match the authenticated
  session. Brokerless/super-admin cross-tenant access requires an explicit,
  audited policy; it is never implicit.
- Authorize tick symbols against the broker's enabled symbol set.
- Use exact subjects only: `rtx5.positions.<login>`,
  `rtx5.accounts.<login>`, account-bound deals such as
  `rtx5.deals.<login>`, and broker/symbol-bound ticks. Do not expose raw paths,
  subjects, or wildcards.
- Validate subject/body identity before forwarding. Every event binds the
  authenticated `broker_id`, server-issued `subscription_id`, and applicable
  account/symbol scope.

Authorization errors reveal neither foreign account existence nor data.

## 4. Versioned event contract

Every UTF-8 JSON text event uses:

```json
{
  "schema_version": 1,
  "event_id": "01J6A5Y9N8D8Q7M6V5W4X3Y2Z1",
  "sequence": 12345,
  "type": "position_opened",
  "broker_id": "achiever-financials",
  "account_login": 200054,
  "symbol": null,
  "subscription_id": "server-issued-opaque-id",
  "event_time": "2026-08-26T12:15:44.123456789Z",
  "data": {}
}
```

- `schema_version` is integer 1. Additive v1 fields are allowed; incompatible
  versions produce a documented error.
- `event_id` is stable and globally unique. Redelivery preserves it.
- `sequence` is a positive 64-bit integer, strictly increasing within
  `(broker_id, stream, account_login-or-symbol)`, assigned at the authoritative
  publisher/replay-log boundary.
- `broker_id`, `subscription_id`, and the applicable positive `account_login`
  or normalized `symbol` are mandatory and must match the subscription.
- `event_time` is RFC3339Nano UTC with `Z`; local or epoch-only time is invalid.
- Prices, money, profit, balance, equity, margin, swap, commission, and volumes
  are canonical base-10 JSON strings and never pass through binary float in the
  authoritative v1 pipeline.
- Unknown additive fields are preserved. Unknown event types do not crash the
  stream and require reconciliation when they may affect authoritative state.

Publish JSON Schema/AsyncAPI fixtures for at least `position_opened`,
`position_updated`, `position_closed`, `position_partial_close`,
`position_pnl_updated`, `deal_created`, `account_updated`, and `tick`. Every
`data` schema includes `snapshot`. Partial position/P&L events are
`snapshot:false`; absence never means deletion. Transfer events identify the
authorized target account separately from any counterparty.

The repository currently contains the JSON Schemas and examples under
[`contracts/websocket/v1`](contracts/websocket/v1/README.md) and a
[draft AsyncAPI document](contracts/websocket/v1/manager-websocket-reconcile-v1.asyncapi.yaml).
These are source acceptance inputs only. Their presence or validation does not
prove runtime server implementation, deployed Achiever verification, or SDK
WebSocket readiness.

## 5. Sequence, duplicate, gap, and recovery semantics

- Same `event_id`/sequence: duplicate; validate then ignore idempotently.
- Reusing a sequence with a different `event_id`, or an `event_id` at a
  different sequence, is protocol corruption. Stop applying that scope, emit a
  protocol error, and require successful replay or authoritative REST
  reconciliation before resuming.
- Lower sequence with another event ID: out of order; do not apply as new state.
- Sequence greater than `last + 1`: gap; stop trusting that scope until replay
  fills it or REST reconciliation completes.
- Sequence tracking is independent per documented subscription scope.

The production v1 protocol uses a durable replay log and accepts a scope-bound
`resume_after` sequence or signed opaque cursor. Document retention, earliest
cursor, maximum replay, duplicates, and cursor expiry. Subscription ack returns
`subscription_id` and `watermark_sequence`. Provide a REST snapshot version
atomically related to that watermark so bootstrap is: subscribe, receive
watermark, fetch snapshot at/through watermark, apply/replay later events.

If replay is explicitly absent, handshake declares `replay_supported:false`.
Every reconnect emits `reconcile_required` before new deltas, and AUJ fetches an
authoritative REST snapshot. This mode cannot claim gap-free delivery.
`resume_unavailable`, expired cursor, invalid payload, gap, consumer lag, and
incomplete replay all explicitly require reconciliation. Loss is never silent.

## 6. Heartbeat, frames, and backpressure

Required defaults:

| Control | Value |
|---|---|
| Upgrade timeout | 10 seconds |
| Maximum incoming message | 64 KiB |
| Maximum outgoing event | 1 MiB |
| Ping interval | 30 seconds |
| Pong/read timeout | 60 seconds |
| Write timeout | 10 seconds |
| Graceful close timeout | 5 seconds |
| Outbound queue | at most 256 messages per connection |

Application frames are UTF-8 JSON text. Binary messages close with `4400`.
Fragmentation is allowed only when the reassembled message stays within 64 KiB.
Compression is disabled unless separately bounded and threat-modeled. RFC 6455
ping/pong and close frames remain valid.

Overflow increments a scoped metric and sends `consumer_lag` then closes, or
immediately closes with `4409`; either requires reconciliation. Never silently
drop. Graceful unsubscribe receives an `unsubscribed` ack. Server restart sends
a retryable close before the deadline when possible.

## 7. Errors and close codes

Pre-upgrade: `400` malformed request, `401` invalid session, `403` Origin/scope,
`429` rate limit, `503` unavailable. Post-upgrade errors have a non-secret stable
code, retryability, and affected subscription ID, never a raw payload/secret.

| Code | Meaning | Action |
|---|---|---|
| `4400` | Invalid/oversized frame or schema | Fix request; reconcile if partial |
| `4401` | Session expired/revoked | Reauthenticate and reconcile |
| `4403` | Origin or scope unauthorized | Do not retry unchanged |
| `4408` | Heartbeat/read timeout | Resume or reconcile |
| `4409` | Consumer lag | Replay/reconcile |
| `4410` | Cursor unavailable/sequence gap | REST reconciliation |
| `4412` | Unsupported protocol/schema | Upgrade client/server |
| `4503` | Restart/unavailable | Backoff, resume or reconcile |

Private codes are stable after release. Normal unsubscribe/shutdown uses `1000`.

## 8. Acceptance tests before unblocking

Tests must prove:

1. exact cookie names/attributes, rotation, old-pair invalidation, logout clear,
   expired/revoked rejection, and no secrets in bodies/URLs/logs/errors/Debug;
2. cookie-only `101` for all four streams and no split principal through legacy
   Bearer/query compatibility;
3. missing/foreign/`null`/wildcard/HTTP Origin rejection and exact HTTPS Origin
   success;
4. broker/account/symbol isolation and exact subjects;
5. every event fixture, exact decimals, additive fields, unknown types,
   cross-scope rejection, and partial-update non-deletion;
6. monotonic per-scope sequence, duplicate/out-of-order behavior, gap replay or
   reconciliation, disconnect replay, expired cursor, and watermark bootstrap;
7. invalid JSON/UTF-8, binary and fragmented frames, size limits, ping/pong,
   timeout, graceful unsubscribe/shutdown, and restart close behavior;
8. bounded-queue lag signaling with no silent drop;
9. unchanged HTTP and optional NATS behavior.

An ignored, explicitly environment-gated Achiever live test must additionally
record deployed contract version, cookie handshake, isolation, observed
schemas, recovery result, and latency distribution without printing credentials
or raw secret-bearing payloads. Only deployed live evidence may change status
from `blocked-contract`; source tests alone do not prove sub-second or
production-ready behavior.
