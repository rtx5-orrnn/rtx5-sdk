# RTX5 WebSocket v1 contracts

[`manager-websocket-reconcile-v1.asyncapi.yaml`](manager-websocket-reconcile-v1.asyncapi.yaml) is the public draft for one cookie-authenticated subscription per connection. `schemas/` contains publisher, delivered-event, subscribe/unsubscribe, and server-control JSON Schemas. `fixtures/` contains secret-free examples. Repository-local Rust tests compile every schema, resolve every local reference, validate every fixture, and validate the document offline against the pinned official AsyncAPI 3.0.0 schema during normal `cargo test`/CI. The vendored schema's exact upstream revision and Apache-2.0 license provenance are documented in [`vendor/asyncapi/README.md`](vendor/asyncapi/README.md).

Publisher events have stable `event_id` and positive authoritative `sequence`, but never contain `subscription_id`; the WebSocket server validates them and binds the server-issued subscription ID for delivery. Reconcile-mode control frames explicitly advertise `replay_supported:false` and `sequence_supported:false`. Connection-local `delivery_sequence` must never be used as a resume cursor.

`reconcile_required` is an explicit server control frame. It follows `subscription_ack` on every new connection generation and tells the consumer to install an authoritative REST snapshot before applying journaled deltas. It is not an application event, replay result, or production-readiness signal. Delivered reconcile-mode events use `delivery-event.schema.json`; authoritative publisher `sequence` is deliberately not copied into that envelope, while an existing stable publisher identity may be retained as optional `publisher_event_id`.

Exact decimal fields are JSON strings in normalized base-10 syntax. JSON numbers, exponent notation, leading zeros, negative zero, and redundant fractional trailing zeros are rejected. Producers must start from database numeric text or an exact decimal type; there is intentionally no float conversion helper.

These fixtures do not authorize adapting legacy `pnl_update`, wildcard subjects, or other raw NATS payloads into v1.

The draft artifact status is `blocked-live`; the SDK capability status remains
`blocked-contract`. This draft and its source tests do not prove the matching
server is deployed, secure, compatible, sub-second, replayable, or
production-ready. No connectable Rust WebSocket runtime ships in this slice.
