# Security Guide

## Hard Rules

- Do not put RTX5 manager credentials in the browser, mobile app, or public JavaScript.
- Do not put NATS URLs or credentials in the browser/mobile app; use a dedicated,
  least-privilege backend service identity restricted to approved account subjects.
- Store manager credentials only on the broker CRM backend.
- Encrypt manager credentials at rest.
- Use TLS for all SDK traffic.
- Use one manager credential per CRM integration.
- Keep manager permissions scoped to what the CRM needs.
- Audit every account, group, finance, and trade operation.

## Recommended Manager Rights

| CRM feature | Required manager right |
|---|---|
| List groups/symbols | Read-only manager/report permissions |
| Create trading accounts | `manage_accounts` |
| Deposit/withdraw/credit | `manage_finances` |
| Place/close/modify admin orders | `manage_trades` |
| Create/update groups | `manage_groups` |
| Export reports | `view_reports` |

Use separate credentials for high-risk operations when possible.

## Logging

Do log:

- broker ID
- manager login
- CRM admin user ID
- request ID
- target account login
- action type
- response status

Do not log:

- manager password
- trader password
- bearer token/session token
- full payment details
- NATS passwords, JWTs, NKey seeds, or credentials-file contents

The optional NATS transport requires `tls://` by default and rejects URL
credentials, query strings, fragments, and server pools. Plain `nats://` is
accepted only for an explicitly opted-in loopback address. The SDK does not
provision NATS users/ACLs or make the internal plaintext listener safe to expose
to the Internet. Use a private network or an approved TLS/mTLS endpoint.

The four legacy Manager WebSocket routes remain `blocked-contract`: the
inspected `/On*` implementation requires a manager token in `?id=`, accepts
every Origin, and lacks a single tenant-scoped ordered event contract. Do not
connect the SDK or a browser to those routes. The proposed secure
`/manager/ws/v1` replacement uses a backend-held HttpOnly same-origin cookie
session, but its specification and fixtures are not a shipped Rust runtime or
evidence of a reviewed, deployed Achiever server. Exact cookies, Origin policy,
tenant authorization, recovery, and acceptance tests are in the
[WebSocket server change specification](../WEBSOCKET_SERVER_CHANGE_SPEC.md).
The [real-time guide](../WEBSOCKET_REALTIME_GUIDE.md) defines the AUJ boundary.
Runtime support remains blocked until security review and a deployed Achiever
canary pass.

## Deployment

The SDK runs inside the broker CRM backend process. It does not require RTX5 backend source code.

Broker delivery package should include:

- SDK git URL or vendored crate zip
- release tag or commit SHA
- integration guide
- Postman collection
- test manager credentials
- production credential handover checklist
