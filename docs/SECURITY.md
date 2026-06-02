# Security Guide

## Hard Rules

- Do not put RTX5 manager credentials in the browser, mobile app, or public JavaScript.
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

## Deployment

The SDK runs inside the broker CRM backend process. It does not require RTX5 backend source code.

Broker delivery package should include:

- SDK git URL or vendored crate zip
- release tag or commit SHA
- integration guide
- Postman collection
- test manager credentials
- production credential handover checklist
