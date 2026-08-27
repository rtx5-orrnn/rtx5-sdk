# RTX5 WebSocket real-time guide

## Status: `blocked-contract`

The SDK does not ship WebSocket support for the legacy `/OnPositionUpdate`,
`/OnDealUpdate`, `/OnAccountUpdate`, or `/OnTick` routes, or for the proposed
secure `/manager/ws/v1` replacement.

The legacy RTX5 `/On*` implementation inspected for this decision requires the
manager access token in `?id=<token>` inside the WebSocket helper, even after
outer session middleware runs. URL credentials can leak through proxies, access
logs, telemetry, traces, and errors. The helper can also use a different
query-token principal from the Bearer principal checked by middleware. The safe
SDK will never call these query-token routes.

The routes also subscribe to global Core NATS wildcards and forward mixed raw
publisher payloads. There is no authoritative versioned schema, account/symbol
scope, universal sequence, replay cursor, or loss notification. A client could
therefore disclose another tenant's data or silently build incorrect state.

There is intentionally no `websocket` Cargo feature, WebSocket dependency,
Rust stream code, or example. Optional NATS support is unchanged and remains a
separate backend-only signal; see
[NATS_REALTIME_POSITIONS_GUIDE.md](NATS_REALTIME_POSITIONS_GUIDE.md).

The optional NATS feature carries account-scoped position signals only. It does
not carry deals, accounts, or ticks and is not an implementation of the secure
four-stream WebSocket protocol.

## Required option-3 server change

RTX5 must implement the cookie, Origin, tenancy, event, ordering, replay,
backpressure, and error contract in
[WEBSOCKET_SERVER_CHANGE_SPEC.md](WEBSOCKET_SERVER_CHANGE_SPEC.md). In brief:

1. explicit cookie login/refresh/logout routes issue and rotate
   `__Host-rtx5_manager_access` and `__Host-rtx5_manager_refresh`;
2. WebSocket auth reads only the access cookie and consumes one validated
   context principal--never a query token;
3. an exact HTTPS Origin allowlist is enforced before cookie authentication;
4. account and symbol authorization produces exact, tenant-scoped subscriptions;
5. one versioned envelope carries exact decimals, event identity, a per-scope
   sequence, and explicit delta/snapshot meaning;
6. recovery is replayable or explicitly requires REST reconciliation, and loss
   or consumer lag is never silent.

Until this is source-implemented, contract-tested, deployed, and live-tested,
all four streams stay `blocked-contract`.

The published [v1 schemas and fixtures](contracts/websocket/v1/README.md) define
shared wire inputs only. Their presence does not prove that the server enforces
them or that the SDK has a WebSocket runtime.

## Future AUJ flow

```text
RTX5 secure cookie-authenticated WebSocket
  -> rtx5-sdk typed scoped stream
  -> AUJ backend state and REST reconciliation
  -> AUJ authenticated WebSocket/SSE
  -> browser UI
```

Only the AUJ backend holds RTX5 credentials and cookies. The browser never
connects to RTX5 and never receives manager credentials, access/refresh cookies,
or raw RTX5 tokens. The future Rust client sends a configured non-secret Origin
and keeps cookies in a private, redacted cookie jar.

## Future configuration (not usable yet)

```env
RTX5_BASE_URL=https://manager.achiever.example
RTX5_WS_ORIGIN=https://auj.example
RTX5_WS_ENABLED=false
```

- `RTX5_BASE_URL` must be HTTPS in production.
- `RTX5_WS_ORIGIN` must exactly match the server's
  `RTX5_WS_ALLOWED_ORIGINS` entry after scheme/host/effective-port normalization.
- Missing, `null`, wildcard, HTTP, and unlisted Origins must fail.
- `RTX5_WS_ENABLED` remains `false` until the deployed contract passes all
  acceptance and live compatibility tests.
- Cookie values never belong in environment variables, URLs, logs, errors,
  metrics labels, Debug output, or frontend responses.

Both cookies require `Secure`, `HttpOnly`, `SameSite=Strict`, `Path=/`, no
`Domain`, and expiry no longer than the corresponding server session TTL.

## Bootstrap and reconciliation

The future safe sequence is: establish the scoped subscription, receive its
authoritative watermark, fetch a REST snapshot bound to that watermark, then
apply later typed events idempotently by `event_id` and sequence.

A position/P&L update is a delta unless explicitly marked as a snapshot. Never
delete a position because it is absent from a partial update. Invalid payloads,
sequence gaps, unavailable cursors, consumer lag, transport errors, and
incomplete reconnect replay require authoritative REST reconciliation.

Current RTX5 has neither watermark-bound snapshots nor resume/replay. Even
subscribe-first followed by a snapshot cannot prove the race is closed. If a
future deployment explicitly omits replay, every reconnect must reconcile
before new deltas are trusted and no gap-free claim is allowed.

## Evidence and claims

Operational metrics should cover connections, reconnects, non-secret handshake
failure classes, event lag, last sequence per scope, duplicates, out-of-order
events, gaps, replay results, reconciliation duration, queue depth,
slow-consumer closes, heartbeat timeouts, and end-to-end latency. Metrics must
not contain secrets, raw payloads, or account PII.

This status is based on source and contract artifacts only. No secure deployed
Achiever handshake, broker isolation, recovery behavior, or sub-second latency
was verified. Do not advertise millisecond, sub-second, gap-free, exactly-once,
or production-ready behavior until the security review passes and credentialed
live evidence exists.
