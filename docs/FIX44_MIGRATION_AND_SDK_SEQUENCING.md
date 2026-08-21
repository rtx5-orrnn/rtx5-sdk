# FIX 4.4 Migration vs SDK Sequencing — Decision

> Historical backend migration analysis. For current SDK behavior and status,
> use [API coverage](API_COVERAGE.md); typed core reads now ship and manager
> order mutations are contract-blocked without network I/O.

## TL;DR (Bottom line)

| Question | Answer |
|---|---|
| **Q1a: Will moving open/close/modify onto FIX 4.4 change the endpoint RESPONSES clients/SDK/CRM consume?** | **No — IF** you keep the REST/WS contract stable and translate FIX `ExecutionReport`s into the existing response shapes behind an adapter layer **AND the order fully fills**. **Yes — IF** you expose FIX-native fields (`ClOrdID`, `ExecType`, `OrdStatus`, LP order id), or switch from today's synchronous "filled" reply to async ack + execution-report semantics, **or once any non-happy outcome (reject/partial/requote) becomes reachable** — which it does the moment a real LP is in the loop. The transport does not force a change; the *outcome space* does. |
| **Q1b: Will it require DB changes?** | **Conditional. Not for the response shape, but yes for correct/durable FIX execution.** Today's `orders`/`positions`/`deals` tables hard-code the internal-fill assumption — they carry **zero** LP/FIX correlation columns, and the existing FIX adapter holds `ClOrdID → OrderID → ExecType` only in an in-memory map with a 5-minute TTL. If you route *real* client execution through FIX you **will need** new columns/tables (`lp_order_id`/`clordid`/`exec_status`/`fix_session`/`last_exec_report`) plus an in-flight position state. If FIX stays a fire-and-forget hedge leg (as today), no schema change is strictly required, but the broker keeps absorbing LP slippage/rejects silently. |
| **Q2: Build the SDK NOW or only AFTER FIX?** | **NOW for the account/finance/group plane; defensibly DEFER the trade-plane methods if trade semantics cannot be frozen now.** The SDK targets the manager/CRM plane (accounts, deposit, groups, dealer trade ops), which is largely independent of execution transport. Current core reads use typed models, while group, symbol, account-list, account-create, and tick-history responses remain `serde_json::Value`; either surface still depends on a stable backend contract. The trade plane is the *only* part exposed to a meaning-shift, and manager order mutations are currently blocked until secure POST contracts exist. If Open Questions 1–2 (agency-vs-hedge, sync-vs-async) cannot be answered now, keeping those methods contract-blocked is a legitimate **partial-wait**, not a failure. |

**Recommendation:** Proceed with the SDK's **account/finance/group plane now** against a frozen, versioned contract. Build the **trade-plane methods now too — but only if** you freeze today's synchronous shapes as the contract baseline; otherwise gate them behind the spec (see "When waiting wins"). Implement FIX 4.4 execution behind an anti-corruption adapter that maps `ExecutionReport`s into the **existing** REST/WS shapes for the fully-filled path, and that adds explicit reject/partial/requote outcomes. Only extend the contract *additively* later for FIX-native fields. **Before any of this: fix the live partial-fill defect in the existing FIX adapter (below) — no agency/STP routing can be trusted until partial aggregation works.**

---

## What exists today (grounded in code)

### Current trade path — fills are internal, not LP-executed
The gateway (Go, chi router, port 8090) **is** the matching engine. Client/web-terminal trades hit three REST endpoints under `/api/v2`:

| Operation | Endpoint | Handler | LP/FIX leg? |
|---|---|---|---|
| Open | `POST /api/v2/orders` | `handlers.PlaceOrder` → `ExecuteMarketOrder` (`services/gateway/handlers/execution.go:472`) | Hedge only, async, post-commit |
| Close | `POST /api/v2/positions/{id}/close` | `handlers.ClosePosition` (`services/gateway/handlers/handlers.go:1244`) | **None** |
| Modify SL/TP | `PUT /api/v2/positions/{id}` | `handlers.ModifyPosition` (`services/gateway/handlers/position_modify.go:89`) | **None** |

Execution is fully **synthetic/internal**: the fill price is the latest bid/ask tick cached in DragonflyDB (`tick:{SYMBOL}`) — `fillPrice = tick.Ask` for buy, `tick.Bid` for sell (`services/gateway/handlers/execution.go:506-527`). There is **no internal order book / no matching against counterparties**. The gateway writes `orders`/`positions`/`deals` rows and adjusts `accounts.balance` inside one DB transaction with the account row locked `FOR UPDATE` (`execution.go:546-557`).

Every trade must resolve a `group_lp_routes` row or it is rejected `403 TRADE_ROUTE_NOT_CONFIGURED` (`execution.go:583-599`). Routing mode `b_book` / LP `ORRNN` = pure internal book. For `a_book`/`hybrid`, the gateway publishes a hedge order to NATS `rtx5.risk.hedge_required` **after** the trader's transaction commits (`execution.go:1108`) — a risk-offset leg only that **cannot fail the trade**. The bridge consumes that subject, runs a SmartOrderRouter, and can send a real FIX 4.4 `NewOrderSingle (35=D)` to T4B. The resulting `ExecutionReport` is written to `lp_fills` and re-published to `rtx5.lp.fill` — **but nothing consumes `rtx5.lp.fill` to reconcile the trader's position** (`services/bridge/nats/subscriber.go:191-210`; grep finds no consumer). So even when a real FIX leg fires, the client-facing fill stays synthetic.

I verified directly: `ModifyPosition` is a bare local `UPDATE positions SET price_sl/price_tp/...` with no LP/FIX interaction (`position_modify.go:210-213`).

> **Caveat — market data is real.** Only *fills* are internal. Ticks come from a live upstream (bridge FIX/T4B QUOTES session or upstream WS) and are confirmed live in prod as of 2026-06-04 (`docs/RTX5_FIX_FEED_HISTORY_DB_VERIFICATION_2026-06-04.md`).

### Current FIX 4.4 state — quotes live, trade code present but gated, stubbed for the use case, AND broken on partial fills
The bridge uses `quickfixgo/quickfix v0.9.6` against T4B (`live-achiever.tp-t4b.app:12333`). A single `FIX44LP` adapter (`services/bridge/adapters/fix44.go`) implements **both** market data and full order entry: `NewOrderSingle (35=D)`, `OrderCancelReplaceRequest (35=G)`, `OrderCancelRequest (35=F)`, and `ExecutionReport (35=8)` parsing (ExecType F/2/1/8/4/5/C → filled/partial/rejected/cancelled/modified/expired). This is far more than a quote-only stub.

But for *this* use case it is effectively stubbed **and, where it does run, it mishandles partial fills**:

- **Partial-fill handling is currently BROKEN (live correctness defect).** This is not a future schema concern — it is a defect in the exact code path the migration would build on:
  - `handleExecutionReport` marks `ExecType="1"` (PARTIALLY FILLED) as `isTerminal = true` (`fix44.go:431-433`).
  - `waitFill` returns on the **first** message off the response channel (`fix44.go:884-895`), and the caller's `defer lp.unregisterPending(clOrdID)` (`fix44.go:929`) then tears the channel down. The handler's send is non-blocking (`select { case entry.ch <- fill: default: }`, `fix44.go:499-502`), so **any later `ExecutionReport` that completes the order is silently dropped**.
  - Net effect: a partial fill is returned as a **terminal "partial"** carrying only the cum-qty-so-far (`CumQty`/`AvgPx`, `fix44.go:476-477`), and the order is considered done.
  - Because `PlaceOrder` forces market orders to **IOC** (`PlaceOrder` → `PlaceAdvancedOrder(... TimeInForce:"IOC")`, `fix44.go:907-916`; `tifToFIX` IOC-forcing at `fix44.go:933-936`), an IOC partial means the **LP cancels the remainder**. The broker is therefore left **under-hedged with no reconciliation** — and `rtx5.lp.fill` is unconsumed, so nothing downstream notices.
  - **Consequence for the migration: no agency/STP routing can be trusted until partial aggregation is fixed.** "Correctly aggregate partials until `OrdStatus` is terminal, and reconcile / re-hedge the IOC residual" is an explicit prerequisite work item (see LATER), separate from the schema columns.
- **Terminal-state is keyed off the wrong tag.** Terminality is derived from `ExecType` (tag 150) rather than `OrdStatus` (tag 39): `fix44.go:427-446` maps `ExecType` `F` AND `2` both to terminal "filled" and `1` to terminal "partial", and `OrdStatus` is consulted **only** for the reject case (`ordStatus=="8"`, `fix44.go:447`). In FIX 4.4 the authoritative running/terminal signal is **`OrdStatus` (39)**: `1`=Partially Filled, `2`=Filled. `ExecType=F` (Trade) can correspond to **either** a partial or a full fill — you must read `OrdStatus` to know which. Keying off `ExecType` means a single `ExecType=F` partial is misclassified as a full fill. This is a defect to replace, not behavior to inherit (see LATER for the corrected rule).
- **SL/TP cannot go over FIX.** Verified at `fix44.go:974-976`: *"T4B does NOT support SL/TP via FIX tags (8013/8014 rejected as 'Invalid tag number'). SL/TP must be managed server-side... We log the requested SL/TP but do not send them."* So "modify SL/TP over FIX" to this LP is **not natively possible** — only price/volume amend (35=G).
- **No "close position" concept in FIX.** Closing a market position must be an opposing `35=D`; `35=F`/`35=G` apply only to *pending* orders. A net/hedged close needs position bookkeeping the bridge does not maintain.
- **TRADE session is opt-in.** It is gated behind `T4B_TRADE_ENABLED` which defaults to `false` (`services/bridge/config/config.go:81`), and prod often runs `LP_MODE=central` (orders POSTed over HTTP to SuperAdmin), bypassing local FIX entirely.
- **Automated path is open-only.** The hedge pipeline (`NATS → SOR`) only ever calls `PlaceOrder` (35=D). `ModifyOrder`/`CancelOrder` are reachable **only** via manual HTTP endpoints (`/api/v1/t4b/order/modify|cancel`), driven by no close/modify event flow (`adapters/adapter.go:12-16` — the `LPAdapter` interface is `Name`/`PlaceOrder`/`IsConnected` only).
- **Zero unit tests** for `35=D/F/G` or `ExecutionReport` parsing (`fix44_test.go` covers only market-data subscription) — which is why the partial-fill defect has gone unnoticed.

### SDK coupling — manager mutations remain contract-gated
This document predates the SDK 0.2.0 typed-read and secure-transport work. The
current crate returns typed positions and opened orders, while manager order
send/close/modify methods return `UnsupportedSecureTransport` without network
I/O until secure POST contracts are supplied. See
[API coverage](API_COVERAGE.md) for the current source-verified surface. The
FIX-versus-manager-plane separation discussed below still applies.

The SDK is explicitly positioned as a **stability layer**: *"Later, the backend can add cleaner JSON REST endpoints without changing CRM code because the SDK becomes the stable interface"* (`docs/CRM_RTX5_SDK_INTEGRATION_PLAN.md:646`); *"Break SDK method names when backend endpoints change"* is listed under **Do Not** (`:1466-1468`).

Important nuance: the SDK's trade methods hit **manager/dealer** endpoints (`/OrderSend`), which the integration plan marks admin/dealer-only. The plan routes normal customer trades through the **trader-token Gateway `/api/v2` plane** instead (`:140-161`, `:383-398`). These are two different planes.

### DB schema reality — internal-fill assumption is hard-coded
| Table | Has LP/FIX correlation? | Evidence |
|---|---|---|
| `orders` | No — no external/LP id, no exec status beyond internal, no routing target | `migrations/003_create_orders.sql:1-15` |
| `positions` | No `lp_order_id`/`clordid`/`exec`/`fix` columns; SL/TP live as `price_sl`/`price_tp`; status enum is only open/closed | `004_create_positions.sql`, `011`, `027` |
| `deals` | No LP/exec/FIX columns | `005_create_deals.sql:1-16` |
| `pending_orders` | No external order id / exec-report fields | `009_add_pending_orders.sql:2-16` |
| `lp_fills` | The **only** persisted LP-exec record; hedge analytics only — **no ticket/position FK**, and `RecordFill()` drops the in-memory `OrderID`/`ClOrdID` | `migrations/014_lp_gateway.sql:6-18` (verified), `tracker/fill_quality.go:46-51` |

A grep for `lp_order_id`/`clordid`/`exec_report`/`exec_status`/`fix_session`/`external_order` across all SQL returns **only** the `central_lp` *config* columns — never execution records. `lp_fills` also has a **dual/divergent definition** (014/098 vs 078), unresolved in prod.

---

## Key architectural distinction

The single most important thing to separate before answering anything:

| | (A) **Execution transport** | (B) **API contract** |
|---|---|---|
| **What it is** | *How* an order reaches the market: internal synthetic fill vs FIX-to-LP | The REST/WS request + response **shapes** the CRM/SDK depend on |
| **Where it lives** | `services/bridge` (FIX), `services/gateway/handlers/execution.go` (internal fill) | The JSON returned by `POST /api/v2/orders`, `/close`, `PUT /positions/{id}`; the WS `{channel,data}` envelopes; the manager `/OrderSend` etc. |
| **Who depends on it** | Risk/treasury, LP relationship, reconciliation | SDK, CRM, web terminal, mobile app |

**A transport change need NOT change the contract — for the fully-filled happy path.** If you put an **anti-corruption / adapter layer** between the FIX engine and the API handlers — one that maps a *terminal, fully-filled* `ExecutionReport` back into today's `ExecutionResult`/close-result/modify-result JSON — clients keep seeing exactly the bytes they see now **when the order fills completely**. The transport becomes an implementation detail behind a stable façade for that case. The contract change is unavoidable for the **other** outcomes a real LP introduces (reject, partial, requote, working/pending), which today's "filled"-only schema cannot express. The danger is when the two layers are conflated and FIX semantics (async ack, partial fills, `ClOrdID`, reject codes) leak through into the wire format the CRM parses.

This distinction is what makes Q1a a *conditional "no" for the happy path only* and Q2 a *"yes, now — with the trade plane gated on a frozen contract."*

---

## Q1a: Will FIX 4.4 change endpoint responses?

**No — if you keep the REST/WS contract stable, translate FIX `ExecutionReport`s into the existing response shapes, AND the order fully fills. Yes — once reject/partial/requote outcomes become reachable, or if you expose FIX-native fields or change to async ack + execution-report semantics.** FIX itself does not force a response change; your *design choice plus the LP's outcome space* does.

### What the current shapes already carry (and don't)
The existing responses are **execution-result-shaped already**, which helps:

- **Open** (`ExecutionResult`, `execution.go:78-89`): `order_ticket`, `position_ticket`, `symbol`, `side`, `volume`, `price`, `commission`, `status:"filled"`, `time`, `action`. It carries a fill price and a status — but a **synchronous** `"filled"` status and **no** FIX correlation (`ClOrdID`, LP order id) and **no** partial/reject vocabulary beyond the happy path.
- **Close** (`handlers.go:1451-1464`): `ticket`, `volume_closed`, `price_close`, `profit`, `swap`, `partial`, `status:"closed"|"partial_closed"`. (Note: this `partial` flag is about *internal partial close volume*, not an LP partial fill — they are different concepts.)
- **Modify** (verified `position_modify.go:226-256`): `ticket`, `status:"modified"`, `sl`/`price_sl`, `tp`/`price_tp`, trailing fields.

So today's shapes **do** carry basic execution metadata (price, status, an internal partial-close flag) but **do not** carry LP/FIX async semantics, LP reject codes, or LP partial-fill vocabulary. The mapping cost is that gap.

### The three ways responses *would* change
1. **If you expose FIX-native fields** — adding `cl_ord_id`, `exec_type`, `ord_status`, `lp_order_id` (as the manual T4B `fillResponse` already does: `{order_id, cl_ord_id, exec_type, ord_status, ...}`). If added **additively** (new optional keys), well-behaved clients ignore them — low risk. If they *replace* existing keys, it's a breaking change.
2. **If outcomes other than full-fill become reachable** — the moment a real LP is in the loop, the call can resolve to **reject, partial fill, requote, or still-working** in addition to filled. None of these can be expressed by today's `status:"filled"`-only contract. Even if you keep the call synchronous (translate-and-block), the contract must still gain reject/partial/requote vocabulary. (See the explicit "zero client change" qualification below.)
3. **If you change sync→async semantics** — today the client gets a terminal `"filled"` in one HTTP round-trip. Real FIX execution is asynchronous: the natural shape becomes **ack-now (`"pending"`/`"accepted"`) + execution-report-later (over WS)**. That is a genuine contract change: clients that block on a synchronous fill must now handle a pending state and a later WS event. This is the highest-impact decision and should be made explicitly, not by accident.

### What "zero client change" actually means (translate-and-block)
Several places in this doc reference keeping `/api/v2` synchronous via **translate-and-block** (issue an async `35=D`, block server-side until a terminal `ExecutionReport`, then return today's `"filled"` JSON). Be precise about what this buys:

- **It preserves the HTTP round-trip shape ONLY for the fully-filled happy path.** For that single outcome, the client sees the same bytes it sees today — genuinely zero change.
- **It does NOT give zero client change overall.** The contract must still gain **reject / partial / requote** outcomes, because a real LP produces them and the current "filled"-only schema cannot represent them. Clients must learn the new reject/partial/requote vocabulary regardless of whether the call stays synchronous.
- **It introduces a new failure mode: a bounded server-side timeout.** Blocking ties an HTTP request to the LP's async latency; you need an explicit server-side deadline (today `waitFill` uses a 10s timeout, `fix44.go:877-901`) and a defined client-facing response for the timeout case.

So "translate-and-block = zero client change" is true *only* for the happy fully-filled path. Everywhere this doc says "zero client change," read it with that qualification.

> **Contract-drift warning (independent of FIX):** `swagger.yaml:1595` already claims `POST /api/v2/orders` returns schema `Position` and `/close` returns `Deal`, but the handlers return `ExecutionResult` and a custom map. Any client coding to swagger field names is **already** mis-parsing. Freezing the contract should fix this drift regardless of FIX.

---

## Q1b: Will it require DB changes?

**It depends entirely on whether FIX becomes the *real client execution path* or stays the *fire-and-forget hedge leg* it is today.**

| Scenario | DB change needed? |
|---|---|
| FIX stays a post-commit hedge leg (status quo), client fill stays synthetic | **No schema change strictly required.** But the broker keeps silently absorbing LP slippage/rejects — `rtx5.lp.fill` is unconsumed, and partials silently under-hedge (see the partial-fill defect above). |
| FIX becomes the authoritative client execution path (agency/STP), or you want durable reconciliation | **Yes — material schema work** — *and* the partial-fill aggregation defect must be fixed first. |

### Existing vs would-need

| Field / capability | Status | Where it should live |
|---|---|---|
| `price_sl` / `price_tp` on positions | **Exists** | `004_create_positions.sql` |
| Internal ticket → fill correlation | **Exists** (internal only) | `orders`/`positions`/`deals` |
| `lp_fills` hedge analytics row | **Exists** but no ticket FK; drops `OrderID`/`ClOrdID` | `014_lp_gateway.sql:6-18` (verified) |
| `lp_order_id` (FIX tag 37) | **Would-need** | new column on a ledger or position |
| `clordid` / `orig_clordid` | **Would-need** | new |
| `exec_status` / `ord_status` (tag 39) | **Would-need** | new |
| `exec_type` (tag 150) | **Would-need** | new |
| `cum_qty` / `avg_px` (tags 14/6) — running aggregate | **Would-need** | new (required for correct partial aggregation) |
| `last_exec_report` (jsonb) | **Would-need** | new |
| `fix_session` / routing target | **Would-need** | new |
| **In-flight/pending position status** | **Would-need** — current enum is only open/closed | `positions.status` |

### Why this is not optional for real FIX execution
The FIX adapter **already** correlates `ClOrdID → OrderID → ExecType/OrdStatus`, but **entirely in an in-memory `pendingOrders` map with a 5-minute TTL and 1000-entry eviction** (`fix44.go:63`, `:401-504`). On bridge restart or under load, the mapping needed to match a late `ExecutionReport` back to a broker ticket is **lost** — and because the channel is torn down after the first message (the partial-fill defect), even *within* one process the completing report is dropped. For reliable FIX close/modify, durable persistence **plus** corrected partial aggregation is effectively **required, not optional**.

There is also a structural mismatch to resolve first: `lp_fills` has **two divergent definitions** (014/098 `slippage_pts`/`created_at` vs 078 `lp_id`/`order_id`/`slippage_bps`), and the manager-backend reader queries the 078 shape while the bridge writer writes the 014 shape and never sets `order_id`. **Any FIX-correlation work must reconcile this split first.**

Decision-shaping question the schema can't answer alone: *Are you routing the **client's** close/modify out to the LP (agency/STP), or only the broker's A-book hedge leg?* Agency routing needs LP correlation **on the client position row itself** plus an in-flight state and partial-fill/reject handling; hedge-only routing can live in a separate hedge-ledger table with no change to `positions`.

---

## Q2: Can the SDK be built now or only after FIX?

**Build the account/finance/group plane now. Build the trade plane now too IF you can freeze trade semantics now; otherwise gate the trade-plane methods (a deliberate partial-wait).** Unbiased reasoning below — including a genuine case for waiting.

### Why "now" is the right call for the non-trade plane (the strong case)
1. **The SDK's primary surface is the manager/CRM plane, which is independent of execution transport.** Accounts, deposit, groups, symbols, reports, manager auth — none of these touch how an order reaches the market. The trading audit confirms trade execution is synchronous Postgres in the gateway and does **not** block on FIX/T4B (`.orchestrator/2026-05-26-trading-audit/sections/TRADING.md:6-10,70-81`), so the account/finance/group flows the CRM needs are unaffected by the LP transport choice.
2. **The SDK separates typed core reads from deliberately flexible surfaces.** Account details, positions, opened orders, deals, ticks, candles, and daily reports are decoded into public models. Group, symbol, account-list, account-create, and tick-history responses remain `serde_json::Value` pending authoritative contracts. A transport swap is safe only when the applicable REST contract and semantics remain stable; typed decoding will explicitly reject incompatible shapes, while flexible callers must validate fields themselves.
3. **The docs explicitly design the SDK as a stability layer** (`CRM_RTX5_SDK_INTEGRATION_PLAN.md:646`, `:1108-1109`, `:1466-1468`). Building it now *is* the recommended way to insulate CRM code from later backend changes — including a FIX migration.
4. **It is a near-term, in-progress deliverable already** (v0.1.x exists; Phase 1 is "SDK Wrapper on Existing APIs", `:1994-2011`). Blocking the *non-trade* plane on FIX would stall the broker-CRM business goal (brokers → CRM → users → accounts/deposit) for no architectural reason.

### The honest counter-argument — and when waiting actually wins
Loose coupling **cuts both ways**. On explicitly flexible `serde_json::Value`-returning surfaces, if a FIX-backed response silently changes a field name (e.g. the order-ticket key), the SDK returns the changed JSON unchanged and the CRM's manual `response.get("...")` lookups can silently return `None`/defaults. **For those flexible surfaces, the break can surface in CRM business logic rather than as an SDK failure** — the worst kind of break to debug. Typed core reads instead return a decode error when a response shape changes incompatibly.

The **trade** methods are where semantics could shift:
- If open/close move from synchronous `"filled"` to **async ack + execution-report**, a CRM that today reads `status:"filled"` synchronously will need a pending-state flow. The current manager order mutations are contract-blocked; any future typed or flexible response contract must represent the changed semantics explicitly.
- Once partial/reject/requote outcomes become reachable, the trade methods' callers must handle outcomes the current contract has no vocabulary for.
- The SDK's trade methods hit **manager/dealer** `/OrderSend` endpoints, while customer trades are meant to go through the trader-token Gateway `/api/v2` plane. If FIX re-plumbs one plane and not the other, the two could diverge — confirm which plane(s) FIX sits under.

**When waiting wins (the steel-manned alternative).** If the team **cannot freeze trade semantics now** — i.e. Open Questions 1 (agency vs hedge-only) and 2 (sync vs async) are still open — then the defensible move is **not** to build the trade-plane SDK methods against a contract that is about to shift underneath them. The coherent alternative is a **deliberate partial-wait**: ship the account / finance / group SDK methods now (the doc's own logic gives these "full confidence"), and **gate the trade-plane methods (`send_order`/`close_order`/`modify_order`) behind the frozen trade-contract spec.** This is not "the SDK loses" — it is recognizing that the trade plane is the *only* surface exposed to a meaning-shift, and pinning a stability layer to an unstable meaning defeats the layer's purpose. Building trade methods now is correct **only** if you simultaneously freeze today's synchronous semantics as the contract baseline (NOW step 1); if you are unwilling to do that freeze, deferring those specific methods is the better call, not the worse one.

### How to hedge if you build the trade plane now (so "now" stays safe)
- **Version the contract** (e.g. `/api/v2` stays frozen; FIX-native additions land in `/api/v3` or as additive optional fields).
- **Use a stable typed trade envelope** (e.g. `{ status, ticket, price, ...optional fix fields }`) once the secure POST contract is authoritative; do not bind the SDK directly to FIX-native fields that the manager contract does not guarantee.
- **Freeze the contract first** (next section), and **audit CRM-side `response.get(...)` call sites** — that, not the SDK, is where a contract change would bite (`docs/CRM_INTEGRATION.md:56-60`).

**Net:** Build the account/finance/group plane now with full confidence. Build the trade plane now **only against a frozen contract through a stable envelope**; if trade semantics cannot be frozen now, defer the trade-plane methods as a deliberate partial-wait until the contract is spec'd.

---

## Recommended sequencing

### NOW
1. **Freeze and version the trade-API contract as an explicit spec — baselining TODAY's synchronous semantics.** Write down the *real* current shapes for `POST /api/v2/orders`, `/positions/{id}/close`, `PUT /positions/{id}`, the WS `{channel,data}` envelopes, and the manager `/OrderSend`/`/OrderClose`/`/OrderModify`. **This step freezes today's synchronous `"filled"` semantics as the v2 contract baseline.** It is therefore *unblocked and executable now* — it does **not** wait on the sync→async decision (LATER step 5, Open Question #2). The sync→async question is deliberately scoped as a **future additive/versioned (v3)** decision so that the LATER decision cannot retroactively reshape what step 1 freezes. Fix the swagger drift (`swagger.yaml:1595/1626` lie about `Position`/`Deal`). Mark which fields are stable vs may-be-extended. This spec is the contract the SDK and the FIX adapter both target.
2. **Build the SDK now against that frozen contract.** Account/finance/group plane with full confidence. Trade plane: build it **only** against the step-1 frozen baseline and expose a stable typed envelope rather than FIX-shaped fields. **If you are unwilling to freeze synchronous semantics in step 1, keep the trade-plane methods (`send_order`/`close_order`/`modify_order`) contract-blocked instead of shipping them** (see "When waiting wins").
3. **Reconcile the `lp_fills` dual definition** (014/098 vs 078) — prerequisite for any FIX-correlation persistence, independent of the SDK.
4. **Fix the partial-fill defect in `fix44.go` before relying on the FIX trade path for anything.** Even if FIX stays hedge-only, the current behavior silently under-hedges on IOC partials. This is a precondition for any agency/STP routing later.

### LATER
5. **Implement FIX 4.4 execution behind an anti-corruption adapter** that maps `ExecutionReport (35=8)` → the **frozen** REST/WS shapes for the fully-filled path, and adds explicit reject/partial/requote/working outcomes. The exec-report translation MUST be corrected versus today's adapter:
   - **Drive terminal/partial/working state from `OrdStatus` (39), not `ExecType` (150).** Treat the order as terminal only when `OrdStatus ∈ {2 Filled, 4 Cancelled, 8 Rejected, C Expired}`. `OrdStatus=1` (Partially Filled) is **non-terminal** — keep the response channel open and keep listening.
   - **Aggregate `CumQty` (14) / `AvgPx` (6) across reports**; do not treat the first partial as final. Distinguish **cumulative** fields (`CumQty`/`AvgPx`) from **last-fill** fields (`LastQty` tag 32 / `LastPx` tag 31) — they answer different questions and the current adapter reads only the cumulative pair.
   - **Replace the `ExecType`-keyed `isTerminal` switch** (`fix44.go:427-446`) — the existing logic is the defect; do not port it forward.
   - **Reconcile / re-hedge the IOC residual.** Because market orders are forced to IOC, a partial leaves a cancelled remainder; the adapter must surface the residual so risk can re-hedge it, rather than dropping it.
   - **Decide explicitly:** synchronous-translate (block until `OrdStatus` terminal, keep `"filled"` for the fully-filled case) **or** async (ack + later WS exec report). Either way the contract gains reject/partial/requote vocabulary and a bounded server-side timeout. If async, treat it as a **versioned, additive (v3)** contract change — not an in-place mutation of the v2 baseline.
6. **Add durable FIX correlation** (`lp_order_id`/`clordid`/`orig_clordid`/`exec_status`/`exec_type`/`cum_qty`/`avg_px`/`last_exec_report`/`fix_session`) and an in-flight position status — only when FIX becomes a real client execution path. Replace the in-memory `pendingOrders` map (5-min TTL) with persistence.
7. **Only additively extend the contract for FIX-native fields** (`cl_ord_id`, `exec_type`, `ord_status`, `lp_order_id`) — new optional keys, never replacing existing ones.

> Note on SL/TP: because **T4B rejects SL/TP over FIX** (`fix44.go:974-976`), "modify SL/TP over FIX" is not achievable against this LP regardless of sequencing. SL/TP stays server-side (gateway SL/TP monitor auto-closes on tick, `jobs/sltp_monitor.go`). The FIX migration scope for modify is at most price/volume amend (35=G), not stops.

---

## Risks & how to de-risk

| Risk | Detail | De-risk |
|---|---|---|
| **Partial-fill handling is broken TODAY** | `ExecType=1` marked terminal (`fix44.go:431-433`); `waitFill` returns on first message and the channel is torn down (`fix44.go:884-895,929`), so the completing report is dropped. IOC partials (`fix44.go:907-916,933-936`) leave the broker under-hedged with no reconciliation. | Fix before any agency/STP routing: aggregate `CumQty`/`AvgPx` until `OrdStatus` terminal; keep the channel open across partials; surface and re-hedge the IOC residual. Add unit tests for multi-report partial sequences. |
| **Terminal-state keyed off `ExecType`, not `OrdStatus`** | `ExecType=F` can be a partial OR a full fill; current switch (`fix44.go:427-446`) misclassifies a single `ExecType=F` partial as filled; `OrdStatus` consulted only for reject (`:447`). | Drive terminality from `OrdStatus` (39) ∈ {2,4,8,C}; treat `OrdStatus=1` as non-terminal. Replace the `ExecType` switch. |
| **Sync vs async semantics** | Today the client gets a terminal `"filled"` in one round-trip; real FIX is async. Flipping this is the biggest hidden contract change. | Decide explicitly. Translate-and-block preserves the round-trip **only for the fully-filled path** and still needs reject/partial/requote vocabulary plus a bounded timeout — it is not "zero client change." If async, version the contract (v3) and emit a `pending` ack + WS exec report. |
| **Partial fills / rejects / requotes (contract gap)** | Internal fills hide these — the trader is always filled at the cached quote regardless of LP outcome (`rtx5.lp.fill` unconsumed). A real LP surfaces partial/reject/requote/working, which the current single-row, open/closed-only schema cannot represent. | Add in-flight/partial position states **and** correct partial aggregation (above) before agency routing; define client-facing reject/requote/timeout responses in the frozen spec. |
| **Idempotency / `ClOrdID`** | FIX needs unique `ClOrdID` per attempt; retries must not double-fill. `CancelOrder` registers response channels under `OrigClOrdID` + a synthetic key and **can collide** on the shared `pendingOrders` map under concurrent cancels (`fix44.go:1078-1087`). | Persist `ClOrdID` keyed to broker ticket; make request handling idempotent; fix the concurrent-cancel map collision. |
| **Reconnection / sequence gaps** | FIX correlation lives only in an in-memory map (5-min TTL, 1000-entry cap); a bridge restart loses the mapping to match a late `ExecutionReport` back to a ticket. | Durable persistence of `ClOrdID → ticket`; replay/recovery on logon. |
| **Symbol mapping / FIX reliability (historical, unverified snapshot)** | A pre-2026-08-21 user-memory note (`fix-quote-flow-symbols`) reported missing T4B ticks for EURUSD and XAUUSD. This document does not verify that condition is current and makes no claim about present live-symbol health. | Re-check the target broker's live feed before execution testing; do not use this historical note as release evidence. The trading audit also reported hedge-order drops on worker-pool overflow with no DLQ. |
| **Coupling trap (contract drift)** | Typed core reads fail decoding when a response shape becomes incompatible. Flexible group, symbol, account-list, account-create, and tick-history callers can still experience silent `response.get(...)` misses after a renamed field. | Freeze the contract; test typed deserialization and audit flexible CRM `response.get(...)` sites; make only additive field changes. |
| **Two-plane divergence** | SDK trade methods hit manager `/OrderSend`; customer trades use trader-token `/api/v2`. FIX must be clear about which plane(s) it sits under. | Confirm and document; apply the adapter under whichever plane(s) actually execute. |
| **`lp_fills` schema split** | 014/098 vs 078 divergence; writer and reader disagree on shape. | Reconcile before any FIX-correlation persistence. |

---

## Open questions for the team (blocking unknowns)

1. **Is the goal to route the *client's* close/modify out to the LP (agency/STP), or only the broker's A-book hedge leg?** This is the pivotal decision — it determines whether `positions` needs LP-correlation columns + in-flight state (agency) or whether a separate hedge ledger suffices (hedge-only). It also gates whether the trade-plane SDK methods can be built now or should be deferred (see "When waiting wins").
2. **Sync or async client semantics?** Will the FIX migration keep the synchronous `"filled"` reply (translate-and-block) or move to ack + async execution report? NOW step 1 freezes today's synchronous semantics as the v2 baseline regardless; this question only governs the *future additive/v3* decision and the trade-plane SDK gating.
3. **In live prod, is `T4B_TRADE_ENABLED=true` (local FIX trade session) or `LP_MODE=central` (HTTP to SuperAdmin)?** The 2026-06-04 doc verifies only the QUOTES feed; it is unknown whether the TRADE session has **ever** logged on or received an `ExecutionReport` from T4B (which is also why the partial-fill defect has never fired in prod).
4. **Which CompID is correct for trade — `TIGER-50071-TRADE` (configs/code) or a `Flexy-50143` identity (UI doc)?** Configs and docs disagree; must be confirmed before relying on either session.
5. **Which `lp_fills` schema is live in prod (014/098 vs 078), and is the unused `order_id` intended as the future LP-order-id key?**
6. **Does any service outside the inspected backend (risk-backend / reconciliation job) consume `rtx5.lp.fill`?** Within the broker backend, nothing does.
7. **Is the "broker CRM" a new app/repo consuming `rtx5-sdk`, or is the existing Manager Panel the CRM?** The SDK plan assumes a distinct CRM backend that does not exist in the inspected repos. This affects who actually depends on the contract.
8. **Will customer trading in the CRM go through trader tokens on Gateway `/api/v2` (documented preference) or via the SDK's manager/dealer endpoints?** Determines which decoupling assumptions hold.
