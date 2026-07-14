# Product requirements

## Summary

The `rtx5-sdk` project is a Rust client library for broker CRM backends that need to connect to RTX5 manager-style APIs. It provides a broker-scoped `Rtx5Client` and module helpers for authentication, account management, group and symbol lookup, market data, trading, finance, and reporting operations. Evidence: `README.md`, `src/lib.rs`, `src/client.rs`, `src/modules.rs`, `docs/API_COVERAGE.md`.

## Problem & context

Inferred: Broker CRM teams need a stable backend-side integration layer so CRM application code can perform RTX5 manager operations without directly handling every raw manager endpoint shape. The existing docs state that the SDK is the broker-facing contract and that broker CRM developers should not need to understand internal RTX5 backend services or raw endpoint details. Evidence: `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`, `docs/CRM_INTEGRATION.md`.

## Target users

Inferred from docs and examples:

| User or actor | How the codebase indicates this user |
|---|---|
| Broker CRM backend developers | The crate is installed as a Rust dependency and used from CRM backend code. Evidence: `README.md`, `docs/CRM_INTEGRATION.md`. |
| Broker admins | Existing docs describe admin approval, RTX5 settings, credential rotation, finance approvals, and audit requirements. Evidence: `docs/CRM_INTEGRATION.md`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`. |
| CRM users or trading clients | Account request flows and account creation request fields include client identity details such as email, first name, last name, phone, country, city, and address. Evidence: `src/types.rs`, `docs/CRM_INTEGRATION.md`. |
| RTX5 manager credential holder | The SDK authenticates with manager login, password, server, and optional broker ID. Evidence: `src/client.rs`, `src/modules.rs`. |

## Functional requirements

The built SDK provides these capabilities:

1. Build an RTX5 client with a base URL, optional broker ID, manager login, manager password, server address, and optional injected HTTP client. Evidence: `src/client.rs`.
2. Connect to RTX5 using manager credentials through `GET /Connect` and store the returned session in memory. Evidence: `src/client.rs`, `src/modules.rs`.
3. Authenticate through a v2 JSON login endpoint at `POST /api/v2/auth/login`. Evidence: `src/modules.rs`.
4. Disconnect a manager session through `GET /Disconnect`. Evidence: `src/client.rs`.
5. Create trading accounts and create-and-deposit accounts through `/AccountCreate` and `/AccountCreateAndDeposit`. Evidence: `src/modules.rs`, `src/types.rs`.
6. List accounts and fetch account details. Evidence: `src/modules.rs`, `docs/API_COVERAGE.md`.
7. List, fetch, create, update, and delete trading groups. Evidence: `src/modules.rs`, `docs/API_COVERAGE.md`.
8. List group symbols, list all symbol names, and fetch symbol details. Evidence: `src/modules.rs`.
9. Fetch last ticks, candle/chart data, and tick history. Evidence: `src/modules.rs`, `examples/market_data.rs`.
10. Send, close, and modify orders, and read positions and orders for a login. Evidence: `src/modules.rs`, `src/types.rs`.
11. Perform finance operations including deposit, withdrawal, credit, correction, and bonus-style balance adjustments. Evidence: `src/modules.rs`, `src/types.rs`, `examples/finance.rs`.
12. Retrieve deal history and daily reports for logins or groups. Evidence: `src/modules.rs`.
13. Call unwrapped RTX5 manager endpoints through a raw GET or raw JSON POST helper. Evidence: `src/modules.rs`.
14. Provide runnable examples for connect, account creation, finance, and market data. Evidence: `examples/connect.rs`, `examples/create_account.rs`, `examples/finance.rs`, `examples/market_data.rs`.
15. Provide a Postman smoke-test collection for selected manager endpoints. Evidence: `postman/RTX5-SDK.postman_collection.json`.

## Non-functional requirements

| Requirement | Evidence |
|---|---|
| The SDK should be consumed server-side by a broker CRM backend, not by browser/mobile clients. | `README.md`, `docs/SECURITY.md`, `docs/CRM_INTEGRATION.md`. |
| Production consumers should pin a release tag or exact commit. | `README.md`, `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`. |
| Manager credentials and manager session tokens should remain server-side. | `README.md`, `docs/SECURITY.md`, `docs/CRM_INTEGRATION.md`. |
| TLS is expected for SDK traffic. | `docs/SECURITY.md`; `Cargo.toml` configures `reqwest` with `rustls-tls`. |
| The SDK accepts mixed RTX5 response shapes by returning `serde_json::Value` and wrapping plain text responses as JSON objects. | `README.md`, `src/client.rs`. |
| Session state is stored in process memory using `tokio::sync::RwLock`. | `src/client.rs`. |
| CI requires Rust formatting and tests on push to `main` and pull requests. | `.github/workflows/ci.yml`. |
| Rate limiting implementation | Not found in codebase. |
| Caching implementation | Not found in codebase. |
| Runtime health endpoint | Not found in codebase; this is a library, not a server process. |

## Success metrics

Not found in codebase. Existing docs recommend monitoring SDK errors and audit logs, but no analytics, metrics endpoint, telemetry collector, or concrete success metric is implemented in this repo. Evidence: `docs/RTX5_BROKER_CRM_INTEGRATION_PLAN.md`, `docs/SECURITY.md`.
