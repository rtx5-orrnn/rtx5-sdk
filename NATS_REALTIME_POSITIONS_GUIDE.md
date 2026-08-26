# RTX5 real-time positions with Core NATS

This guide shows how a **server-side** Rust application can combine the SDK's
optional Core NATS position stream with the authoritative RTX5 HTTP API. The
result is low-latency position signals without a continuous REST polling loop.

The intended flow is:

```text
RTX5 publishers
    -> Core NATS subject rtx5.positions.<login>
    -> CRM/AUJ backend using rtx5-sdk
    -> backend-owned authenticated WebSocket or SSE
    -> browser/mobile UI

RTX5 HTTP /Positions
    -> authoritative snapshot at bootstrap and reconciliation only
```

NATS is a change-signal transport in this implementation, not the
authoritative position ledger. The browser or mobile app must never receive the
NATS URL, username, password, credentials file, JWT, or seed.

## 1. Enable the optional feature

Add the SDK with its `nats` feature to the backend application's `Cargo.toml`:

```toml
[dependencies]
rtx5-sdk = { path = "../rtx5-sdk", features = ["nats"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

For a registry or Git dependency, keep the same `features = ["nats"]` setting
and replace only the dependency source. Without this feature, existing HTTP-only
applications do not compile or pull in the NATS transport.

## 2. Configure server-side environment variables

### Exact AUJ location

Put the NATS connection values in:

```text
AUJ-Backend/.env
```

This path means the `.env` file at the root of the **consuming AUJ backend
repository**. It does **not** mean `rtx5-sdk/.env`; the SDK is a library and
does not own or load the AUJ runtime environment.

Copy this block into `AUJ-Backend/.env` and replace every placeholder locally:

```dotenv
RTX5_NATS_URL=tls://<host>:4222
RTX5_NATS_USER=<dedicated-user>
RTX5_NATS_PASSWORD=<password>
```

Never paste real values into chat, source control, documentation, browser code,
or mobile code, and never commit the populated `.env`. After the values have
been added locally or injected by the deployment secret manager, live
connectivity and event-delivery testing can proceed.

The RTX5 provider must also:

- actually publish position events on `rtx5.positions.<account-login>`;
- grant the AUJ service identity subscribe-only access to the assigned account
  subjects (no broad wildcard or publish permission); and
- provide its CA certificate and trust-installation requirements when the TLS
  certificate is private or self-signed. The current SDK uses the runtime's
  trusted CA store; it does not expose a custom-CA environment variable.

Existing RTX5 Manager HTTP credentials authenticate a different protocol and
cannot replace the broker/provider NATS credentials. Likewise, a local
`nats://localhost:4222` instance cannot deliver remote broker position events
unless the provider explicitly publishes or bridges those events into it.

The complete example uses these variables:

| Variable | Purpose |
|---|---|
| `RTX5_BASE_URL` | HTTPS URL for the RTX5 Manager API |
| `RTX5_BROKER_ID` | Broker scope used by the HTTP manager client |
| `RTX5_MANAGER_LOGIN` | Manager login for HTTP authentication |
| `RTX5_MANAGER_PASSWORD` | Manager password for HTTP authentication |
| `RTX5_SERVER` | RTX5 server identifier expected by manager auth |
| `RTX5_ACCOUNT_LOGIN` | One positive decimal account login to subscribe to |
| `RTX5_NATS_URL` | One NATS endpoint, normally `tls://host:4222` |
| `RTX5_NATS_USER` | Dedicated least-privilege NATS service username |
| `RTX5_NATS_PASSWORD` | Password for that NATS service identity |

Inject these values from the backend's secret manager or protected runtime
environment. Do not commit a populated `.env` file. For example, a production
secret configuration could expose names such as:

```powershell
$env:RTX5_BASE_URL = "https://broker.example.com/manager/api"
$env:RTX5_BROKER_ID = "example-broker"
$env:RTX5_MANAGER_LOGIN = "<secret-manager-reference>"
$env:RTX5_MANAGER_PASSWORD = "<secret-manager-reference>"
$env:RTX5_SERVER = "broker.example.com:443"
$env:RTX5_ACCOUNT_LOGIN = "100001"
$env:RTX5_NATS_URL = "tls://nats.internal.example.com:4222"
$env:RTX5_NATS_USER = "<dedicated-service-user>"
$env:RTX5_NATS_PASSWORD = "<secret-manager-reference>"
```

The placeholders above are not working credentials.

### TLS and local plaintext

The builder accepts `tls://` by default. It rejects plaintext remote NATS,
credentials embedded in a URL, query strings, fragments, whitespace, and
multi-server URL strings.

Plaintext is available only for an explicitly opted-in loopback address during
local development:

```rust
let nats = NatsPositionClient::builder()
    .server("nats://127.0.0.1:4222")
    .allow_insecure_loopback(true)
    .auth(NatsAuth::UserPassword {
        username: "local-service".to_string(),
        password: NatsSecret::new("local-development-only")?,
    })
    .connect()
    .await?;
```

This opt-in never permits a non-loopback plaintext host. Do not expose an
internal plaintext NATS listener directly to the Internet.

## 3. Choose one authentication mode

NATS authentication is separate from RTX5 Manager HTTP authentication.

### Username and password

```rust
use rtx5_sdk::{NatsAuth, NatsPositionClient, NatsSecret};

let nats = NatsPositionClient::builder()
    .server(std::env::var("RTX5_NATS_URL")?)
    .client_name("auj-position-gateway")
    .auth(NatsAuth::UserPassword {
        username: std::env::var("RTX5_NATS_USER")?,
        password: NatsSecret::new(std::env::var("RTX5_NATS_PASSWORD")?)?,
    })
    .connect()
    .await?;
```

`NatsSecret` is zeroized on drop on a best-effort basis, and SDK `Debug` output
redacts authentication material. The application must still avoid logging its
environment or secret inputs.

### NATS credentials file

For a standard NATS JWT/NKey credentials file, mount the file into the backend
runtime and pass only its protected path. If AUJ chooses to name that path with
`RTX5_NATS_CREDENTIALS_FILE`, it must select the credentials-file branch in its
application code shown below; the SDK does not automatically read `.env` or
switch authentication modes:

```rust
use rtx5_sdk::{NatsAuth, NatsPositionClient};
use std::path::PathBuf;

let nats = NatsPositionClient::builder()
    .server(std::env::var("RTX5_NATS_URL")?)
    .client_name("auj-position-gateway")
    .auth(NatsAuth::CredentialsFile(PathBuf::from(
        std::env::var("RTX5_NATS_CREDENTIALS_FILE")?,
    )))
    .connect()
    .await?;
```

Protect the mounted file with OS/container permissions. Never copy its JWT or
seed into source code, application logs, a browser bundle, or a mobile app.

## 4. Subscribe first, then bootstrap from HTTP

`subscribe_positions(login)` accepts only a positive `i64` and constructs
exactly `rtx5.positions.<login>`. It does not expose wildcard or arbitrary
subject subscription.

The subscription initially emits `Connection(Connected)` and then
`ReconcileRequired(Bootstrap)`. Handle the bootstrap reconciliation by fetching
`trading().positions(login)`. This ensures the live subscription exists before
the snapshot is read and narrows the startup race window.

The repository includes a runnable example:

```powershell
cargo run --example nats_positions --features nats
```

A complete consumer loop looks like this:

```rust
use rtx5_sdk::{
    NatsAuth, NatsPositionClient, NatsSecret, PositionEvent,
    PositionStreamItem, Rtx5Client,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let http = Rtx5Client::builder()
        .base_url(required("RTX5_BASE_URL")?)
        .broker_id(required("RTX5_BROKER_ID")?)
        .manager_login(required("RTX5_MANAGER_LOGIN")?)
        .manager_password(required("RTX5_MANAGER_PASSWORD")?)
        .server(required("RTX5_SERVER")?)
        .build()?;
    http.connect().await?;

    let nats = NatsPositionClient::builder()
        .server(required("RTX5_NATS_URL")?)
        .client_name("auj-position-gateway")
        .auth(NatsAuth::UserPassword {
            username: required("RTX5_NATS_USER")?,
            password: NatsSecret::new(required("RTX5_NATS_PASSWORD")?)?,
        })
        .connect()
        .await?;

    let login = required("RTX5_ACCOUNT_LOGIN")?.parse::<i64>()?;
    let mut stream = nats.subscribe_positions(login).await?;

    while let Some(item) = stream.recv().await {
        match item {
            PositionStreamItem::Connection(state) => {
                // Update transport health metrics. Reconnected is followed by
                // ReconcileRequired(Reconnected).
                println!("nats_connection={state:?}");
            }
            PositionStreamItem::Event(event) => {
                handle_event(event).await?;
            }
            PositionStreamItem::ReconcileRequired(reason) => {
                let snapshot = http.trading().positions(login).await?;
                // Replace this account's backend state atomically, then publish
                // that new state through the backend's authenticated UI channel.
                println!("reconcile={reason:?} open_positions={}", snapshot.len());
            }
            PositionStreamItem::InvalidPayload { subject, reason } => {
                // The SDK queues ReconcileRequired(InvalidPayload) next.
                eprintln!("invalid_position_event subject={subject} reason={reason}");
            }
            PositionStreamItem::TransportError { message } => {
                // The SDK queues ReconcileRequired(ConnectionError) next.
                eprintln!("nats_transport_error={message}");
            }
        }
    }

    nats.drain().await?;
    Ok(())
}

async fn handle_event(event: PositionEvent) -> Result<(), Box<dyn std::error::Error>> {
    // Preserve and process event.payload as heterogeneous JSON. Apply only
    // event variants for which the application has explicit merge semantics.
    // Then fan out a sanitized account-scoped message through the backend's
    // authenticated WebSocket/SSE layer.
    println!(
        "position_signal login={} type={:?} subject={}",
        event.login, event.event_type, event.subject
    );
    Ok(())
}

fn required(key: &'static str) -> Result<String, Box<dyn std::error::Error>> {
    std::env::var(key).map_err(move |_| format!("{key} is required").into())
}
```

Do not add `positions_all()` or `positions(login)` to a timer. The account-scoped
REST call is used only for bootstrap and explicit reconciliation. The
manager-wide `positions_all()` method remains available for manual compatibility
work, not as a live transport.

## 5. Handle every stream item

| Item | Meaning | Required backend action |
|---|---|---|
| `Connection(Connected)` | The exact-login subscription was created and flushed | Mark the stream connected; wait for the following bootstrap item |
| `Connection(Disconnected)` | The Core connection dropped | Mark data potentially stale; do not claim continuity |
| `Connection(Reconnected)` | The client reconnected | Mark connected; the SDK emits `ReconcileRequired(Reconnected)` next |
| `Connection(LameDuckMode)` | The server is preparing to shut down | Alert/observe and expect migration or disconnect behavior |
| `Event(PositionEvent)` | Valid JSON object from the exact subscribed subject | Process idempotently, preserve unknown fields, and fan out only sanitized data |
| `ReconcileRequired(Bootstrap)` | Initial authoritative state is required | Fetch `trading().positions(login)` and atomically install the account snapshot |
| `ReconcileRequired(Reconnected)` | Events may have been missed while disconnected | Fetch and install a fresh account snapshot |
| `ReconcileRequired(ConnectionError)` | An asynchronous transport error occurred | Fetch a snapshot when HTTP is healthy; retain degraded health until reconciled |
| `ReconcileRequired(InvalidPayload)` | A message could not be trusted or decoded | Fetch a snapshot because the corresponding change could not be applied |
| `ReconcileRequired(StatusEventsLagged)` | Local status handling fell behind | Fetch a snapshot and record a consumer-health incident |
| `InvalidPayload { subject, reason }` | Malformed JSON, non-object JSON, subject mismatch, or invalid/cross-account identity | Log only safe metadata; the SDK queues an invalid-payload reconciliation |
| `TransportError { message }` | Recoverable NATS client/server/slow-consumer error | Record the error; the SDK queues a connection-error reconciliation |

Call `PositionSubscription::unsubscribe().await` when removing one account
subscription. Call `NatsPositionClient::drain().await` during graceful backend
shutdown so buffered client operations can complete.

## 6. Understand the event envelope

`PositionEvent` exposes:

- `login`: the positive account login supplied to `subscribe_positions`;
- `subject`: the exact constructed subject;
- `event_type`: the non-empty top-level `type`, falling back to top-level
  `action`, when present;
- `payload`: the complete decoded `serde_json::Value`, including unknown fields.

For example, a canonical-style open signal may look like:

```json
{
  "event_id": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "schema_version": 1,
  "type": "position_opened",
  "data": {
    "account_login": 100001,
    "position_ticket": 7654321,
    "symbol": "EURUSD",
    "side": "buy",
    "volume": "1.00"
  }
}
```

A lightweight legacy close signal may instead look like:

```json
{
  "type": "position_closed",
  "data": {
    "ticket": 7654321,
    "profit": 12.34,
    "swap": -0.15
  }
}
```

And a tick revaluation signal can be a partial batch:

```json
{
  "type": "position_update",
  "data": [
    {
      "account_login": 100001,
      "ticket": 7654321,
      "price_current": 1.08542,
      "profit": 12.34
    }
  ]
}
```

Do not treat a `position_update` array as a complete account snapshot or delete
positions missing from that array. Publishers on this subject family use
heterogeneous shapes. Unknown event types and additive fields remain valid and
are preserved in `payload` for forward compatibility.

When `login` or `account_login` appears at the payload root, inside a `data`
object, or inside objects in a `data` array, the SDK requires it to be a
positive JSON integer matching the subscribed login. A mismatch, malformed
identity, or duplicate identity fields produces `InvalidPayload` and then a
reconciliation request. Some legacy payloads omit login entirely; their exact
account routing comes from the restricted leaf subject.

## 7. Reconnect and reconciliation behavior

This client uses a **Core NATS subscription**. It is ephemeral and may lose
messages during a network disconnect, process restart, slow-consumer condition,
or other backpressure failure. Core NATS supplies no SDK sequence number,
resume cursor, replay, acknowledgement, deduplication, total-order, or gap-free
guarantee.

A server may have JetStream enabled, and a matching server-side stream may
capture some messages, but that does not turn this SDK's Core subscription into
a durable consumer. Current publishers can mix best-effort Core events and a
JetStream-backed trade outbox on the same subject family, so the subject name
alone does not establish one durability guarantee.

The safe recovery policy is:

1. Subscribe to the exact account subject.
2. On `Bootstrap`, fetch `trading().positions(login)` and atomically establish
   the backend's account state.
3. Between reconciliations, process understood events idempotently and preserve
   unknown JSON.
4. On every reconciliation item, fetch a new account-scoped snapshot and
   atomically replace/reconcile local state.
5. Keep the UI marked stale/degraded if reconciliation cannot complete; retry
   based on application-level backoff, not a permanent polling interval.

JetStream durable consumer, acknowledgement, resume, and replay support is
**not implemented** by this SDK. It requires a separate server and client
contract for identity, ACLs, durable ownership, retention, delivery policy,
acknowledgements, redelivery/deduplication, sequence semantics, and a versioned
event schema.

## 8. Fan out to browser/mobile safely

Only the CRM/AUJ backend connects to NATS. After validating and applying an
event, the backend may publish a sanitized account-scoped update over its own
authenticated WebSocket or SSE endpoint.

The UI channel must independently enforce authentication, account ownership,
broker tenancy, authorization, bounded queues/backpressure, and reconnect
snapshot behavior. Never proxy arbitrary NATS subjects and never embed NATS
service credentials in client JavaScript, application configuration returned to
the UI, mobile resources, URLs, telemetry, or error responses.

## 9. Observability

Recommended backend metrics and structured fields include:

- current connection state and time of the last state transition;
- exact account login (subject may be sensitive; avoid logging credentials or
  full payloads);
- count of events by safe `event_type` label, with unknown types grouped to
  avoid unbounded metric cardinality;
- reconciliation count and duration by `ReconcileReason`;
- HTTP reconciliation failures and time since last successful snapshot;
- invalid-payload and transport-error counts;
- WebSocket/SSE fan-out queue depth, dropped messages, and connected clients;
- application processing latency where a trustworthy committed event timestamp
  exists.

Do not promise a hard sub-second SLA from the client API alone. Measure
commit-to-backend and backend-to-UI latency in the deployed environment, and
alert separately on transport health and authoritative reconciliation health.

## 10. Troubleshooting

### `MissingConfig("nats_server")` or `MissingConfig("nats_auth")`

The builder is missing `.server(...)` or `.auth(...)`. Supply both before
calling `.connect()`.

### `plaintext NATS requires explicit loopback opt-in`

Use a production `tls://` endpoint. For a local broker only, use a loopback
`nats://localhost:4222` or `nats://127.0.0.1:4222` URL and explicitly call
`.allow_insecure_loopback(true)`. The option cannot enable plaintext remote
hosts.

### Connection failed

Check DNS/routing from the backend runtime, NATS listener reachability, TLS
certificate trust and hostname, credentials-file permissions, service username
and password, and server authorization. SDK errors intentionally omit secret
details; inspect server-side NATS logs using the service identity and timestamp.

### Position subscription or flush failed

Confirm the dedicated identity has subscribe permission for the exact
`rtx5.positions.<login>` leaf subject. A wildcard grant is not required for a
single-account subscription.

### Events arrive but the UI is still stale

Verify the backend consumes every `PositionStreamItem`, completes bootstrap and
reconnect snapshots, applies or forwards supported payload variants, and emits
through its own authenticated UI channel. Also inspect its fan-out queue and
client reconnect/snapshot handling. Do not solve this by giving the UI direct
NATS access.

### Duplicate or missing changes

Make event application idempotent where an `event_id` or stable domain key is
available. Missing changes across a disconnect are expected with Core NATS;
the required recovery is the account-scoped REST snapshot. This SDK does not
provide durable replay.

### `InvalidPayload`

Record the safe `reason`, event type if available, account scope, and a payload
fingerprint rather than raw secret-bearing data. The following
`ReconcileRequired(InvalidPayload)` is the signal to restore authoritative
state through HTTP.

## 11. Production checklist

- [ ] The subscriber runs in an approved backend/private network, not in a
  browser or mobile client.
- [ ] The NATS endpoint uses TLS (or an approved private transport terminating
  at a TLS NATS endpoint); remote plaintext is not exposed.
- [ ] A dedicated service identity is provisioned; existing broad manager or
  gateway credentials are not reused.
- [ ] Subscribe ACLs grant only explicitly assigned
  `rtx5.positions.<login>` subjects. Publish and wildcard rights are absent
  unless independently required and reviewed.
- [ ] Broker/account tenancy is verified through an authoritative mapping in
  addition to the subject suffix.
- [ ] Secrets come from protected runtime injection, are absent from source and
  logs, and credentials-file permissions are restricted.
- [ ] The backend subscribes before its bootstrap snapshot and handles every
  `ReconcileRequired` reason.
- [ ] `trading().positions(login)` is used only for bootstrap/reconciliation;
  no continuous position polling loop exists.
- [ ] NATS events are processed idempotently and unknown JSON is preserved or
  safely triggers application-level reconciliation.
- [ ] Browser/mobile clients receive only the backend's authenticated,
  authorized WebSocket/SSE contract and never NATS credentials.
- [ ] Connection, invalid-payload, reconciliation, staleness, and fan-out health
  are monitored and alerted.
- [ ] Operators understand that Core NATS is not durable and JetStream
  durable/resume/replay support is not implemented.
- [ ] Failure and reconnect behavior is tested in staging with non-production
  credentials before rollout.

This repository's automated tests validate the SDK behavior with local test
fixtures. They do not prove connectivity, ACL correctness, latency, or delivery
behavior in any production RTX5/NATS environment.
