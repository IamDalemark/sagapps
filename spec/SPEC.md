# Sagapps project specification — V1

**Status** · Approved 13 December 2026 at `ba244f7` · Android pilot · [Approved capability map and module specifications](capability-map.md)

## Objective

A student should be able to compare mobile service near a future boarding house without sharing a location. A commuter who opts in should be able to document a dead zone while offline and later check the reward for that observation. An LGU analyst should be able to compare carriers by area and see exactly where the evidence runs out.

The product measures service experienced by participating phones. A weak result can motivate a field check. It cannot by itself establish regulatory noncompliance, indoor coverage for a particular building, or representative performance for the entire population.

### Pilot and scope

Use one configurable Philippine pilot area. Iloilo City is the example, with an explicit allowlist of H3 cells covering the selected neighborhoods. Use Asia/Manila for all period boundaries. Seed carrier labels for Globe, Smart and DITO, version the operator mapping, and preserve ambiguous, roaming or unsupported observations as ineligible. Never infer a network from a number prefix.

The approved scope includes Android, background and manual collection, a free map, independent checks, gap incentives, paid access simulated in the app, batch proofs and test SGP. The defaults below form the approved development baseline. Validate device behavior, pilot geography and external providers before field use. Store a version and effective time for each policy. Never apply changed rates retroactively.

| Person | Entry and primary actions | Evidence of success |
| --- | --- | --- |
| Visitor | Open Map, search the local area list, compare carrier, period and context, inspect bounties | Can identify both an observed gap and an area lacking evidence without signing in |
| Contributor | Sign in, use Measure, enable or pause collection, inspect History and Earnings, link a test wallet in Settings | Can trace a queued reading to a decision, proof, credit and test transfer or see a reason for delay |
| Buyer | Open Reports, select area and period, simulate an order, inspect tables and export CSV | Authorized comparisons reproduce the published snapshot with suppression intact |
| Operator | Use restricted operations in the same API for pilot settings, review, funding, batch status and reconciliation | Each decision records actor, time, reason, policy and outcome without exposing personal data in logs |

Map is the first screen. Show Measure, History, Earnings and Settings to contributors and Reports to buyers. Accounts may hold both roles. Use English text, readable units, screen-reader labels, scalable text and shapes or words alongside color. Show offline, empty, permission-denied, pending, stale and retry states where applicable. Label all simulated purchases and token balances as test-only with no cash value.

## Architecture and trust

```text
Android app (React Native + Expo native build)
   ├─ Mapbox basemap + Sagapps area overlays
   ├─ Android radio/location adapter + encrypted queue
   └─ HTTPS /v1
          │
Rust monolith (one binary, one deployment)
   ├─ HTTP handlers and in-process domain modules
   ├─ probe endpoints, scheduled jobs, durable outbox and chain reconciler
   ├─ PostgreSQL (one database, module-owned tables)
   └─ JSON-RPC → peaqEVM test contracts (batch registry, test SGP, distributor)
```

The [map](capability-map.md) defines provider dependencies. Each module owns writes to its tables. Consumers call typed Rust interfaces or consume versioned facts. Shared HTTP middleware supplies an authenticated principal or anonymous context. A single composition root routes lifecycle events such as account erasure to data owners. It contains no reward or verification rules. No separate broker, analytics service or administrative deployment is required.

A transaction stores each state change alongside its outbox fact. Background workers lease rows, retry with backoff and record processed event IDs per consumer in the consumer transaction. Recover expired leases. Alert on repeated failures after five attempts and support operator replay with the same business key. Keep network calls outside database transactions. RPC failure must leave evidence and credits intact. A server can omit data or make a bad decision before anchoring. A proof detects later changes to what it actually committed. No public ledger can verify the physical measurement by itself.

### Shared data and API rules

- Use UUIDs for private records, UTC instants in RFC 3339, half-open time ranges, H3 indexes as hexadecimal strings and versioned JSON. Record capture, receipt and decision time separately. Represent missing measurements as `null` plus a reason. Never encode failure as a zero speed.
- H3 resolution 8 is the measurement cell and map unit. Its resolution 7 parent is the sales area. Show cell boundaries and area IDs with friendly place names. These cells do not follow barangay boundaries. Keep exact coordinates transient on the phone, convert before queueing and reject coordinates at the API. Treat even a cell with a timestamp as sensitive. See [H3 cell sizes](https://h3geo.org/docs/core-library/restable/).
- Use HTTPS, scoped bearer sessions and server-side object authorization. Prefix all routes below with `/v1`. Authenticated mutations use a caller-scoped `Idempotency-Key` with request digest. Identical retries recover the outcome, changed payloads return 409. Recheck current authorization before replay. Retain business uniqueness constraints beyond the 7-day response cache. Never cache credentials or downloadable reports in that cache.
- Return 201 for creation, 202 for queued work, 400 for malformed input, 401 for missing authentication, 403 for forbidden actions, 404 for unavailable private IDs, 409 for conflicts, 422 for invalid facts and 429 with retry guidance for rate limits. Errors include stable `code`, safe `message` and `request_id`. Paginate lists by opaque cursor, at most 100 items. Deny unknown sensitive fields.
- Store SGP in integer micro-SGP (1 SGP = 1,000,000 units), transmit amounts as decimal strings and use checked arithmetic. Shopper-facing prices are simulated PHP centavos. Never imply convertibility. Record each policy version on evidence, credits and releases.
- Access to private observations is limited to owners and purpose-specific internal workers. A reviewer sees a pseudonymous evidence summary only. Encrypt network traffic, database volumes, backups and local queues. Redact credentials, wallet links, location, IPs and payloads from logs and crash reports. No advertising identifiers, continuous routes or contact lists. Use a separate public Mapbox token with minimum scopes and explain basemap requests in consent.
- Keep identifiable measurement evidence and its private receipt material at most 30 days after capture. Purge expired records daily and on account erasure within 24 hours, including derived personal indexes. Keep irreversible public chain records, already published aggregates and minimal unlinkable accounting totals. Retire encrypted backups within 30 days and reapply deletion tombstones before restore. Explain these limits before opt-in. No sale of individual data.
- Track counts by state, queue age, publication freshness, suppressed groups, duplicate attempts, probe health and unsettled totals without per-person metric labels. Alert on missing scheduled publication, stalled chain jobs or a ledger imbalance. Cut off new payouts on imbalance while continuing measurements.

### Shared operational rules

- For both registry writes and payouts, require a successful canonical receipt, the expected event from the configured contract and matching read-back state. Require the finalized block to cover the transaction when the RPC supports finality. Otherwise use 12 subsequent canonical blocks only as a provisional testnet rule. Mine the same depth in local tests. Mark the method used on every receipt. A changed block hash before confirmation returns the attempt to pending. A conflict after confirmation pauses affected chain writes and alerts the operator.
- Before activation, the operator records the area allowlist, permitted carrier codes, contributing roster, offer budgets, funding, policy version, release calendar and named reviewers. A visitor outside the roster can still browse. In this pilot at most 100 enrolled accounts hold collection grants at once. Roster replacement never reuses a vacancy in an existing offer. Keep coverage, entitlement and funding policies in the same versioned configuration for all modules.
- The release calendar specifies Thursday 01:00 Manila time for the week ending Monday 00:00. An operator marks each release available for purchase only after checking the published digest and disables sales on quarantine. A catalog entry contains a fixed list of sellable area and week combinations with at least one published metric. This avoids granting a paid order on the basis of a client preview alone.
- After deletion, retain only opaque payment and batch references needed for reconciliation. Once public writes may have landed, continue checking them without an account link. Never infer that account erasure can revoke an on-chain claim.

## Tech stack

| Layer | Proposed baseline and constraint |
| --- | --- |
| Repository | Git on main, npm lockfile, Cargo.lock and pinned Foundry dependencies. Keep secrets and local deployment keys outside Git. |
| App | Node 22 LTS, TypeScript 5.9 strict, [Expo SDK 55 with React Native 0.83 and React 19.2](https://expo.dev/changelog/sdk-55), Expo Router, expo-location, TaskManager, SecureStore, SQLite and a Kotlin Expo module. Android 12+ for the pilot. Use SDK-compatible Expo package versions. |
| Maps | [@rnmapbox/maps 10.2.x](https://rnmapbox.github.io/docs/install) in a development build. Expo Go cannot load this native module. H3 v4-compatible indexing and boundary fixtures shared across Rust and the app. |
| Server | Rust 2024 edition, stable toolchain ≥1.85 subject to locked crate requirements, Axum 0.8, Tokio 1, SQLx 0.8, PostgreSQL 17 and h3o 0.8. Use ordinary indexed H3 columns. |
| Contracts | Solidity 0.8.26, Paris EVM target, OpenZeppelin Contracts 5.1, Foundry 1.x and Alloy 1.x. Isolated Anvil chain 31337 locally. Candidate public target is [Agung, chain 9990](https://chainlist.org/chain/9990) for peaqEVM. Confirm active network, funded test account, RPC, supported EVM target and explorer before external testing. Refuse mainnet, mismatches and unverified contract bytecode. |

These are baseline choices, not tested dependency locks. Resolve the exact versions together at scaffold time and record them in the repository. The coursework tools are optional. Retain the useful demonstrations of local contract behavior, access restrictions, events, tests and testnet receipts using this stack.

## Commands

These commands specify the future developer interface. Run from the repository root with Docker Compose v2, Android SDK and an attached device, Node/npm, SQLx CLI 0.8, Rust and Foundry installed. Supply `DATABASE_URL` for a disposable local database, a separate `TEST_DATABASE_URL`, public app configuration and local signer credentials through the environment. Never put secret values in Expo public variables. Use separate terminals for long-running processes.

```sh
docker compose up -d --wait db
sqlx migrate run --source backend/migrations
npm ci --prefix mobile
(cd contracts && forge install)
anvil --chain-id 31337
(cd contracts && forge script script/Deploy.s.sol:Deploy --rpc-url http://127.0.0.1:8545 --broadcast --account sagapps-local)
cargo run --manifest-path backend/Cargo.toml --bin sagapps -- serve
npm --prefix mobile run android -- --device
npm --prefix mobile run start -- --dev-client
```

The local deployment script exports addresses and code hashes to an ignored local manifest for the backend. A physical phone uses a reachable HTTPS development endpoint. Do not use a USB tunnel or Wi-Fi for scored cellular tests. The Android command builds and starts Metro on first run. Use the start command for later sessions. The verification suite provisions isolated databases from `TEST_DATABASE_URL` and refuses the configured application database.

```sh
cargo build --manifest-path backend/Cargo.toml --locked
cargo fmt --manifest-path backend/Cargo.toml --all -- --check
cargo clippy --manifest-path backend/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path backend/Cargo.toml --locked --all-targets
npm --prefix mobile run lint
npm --prefix mobile run typecheck
npm --prefix mobile test -- --runInBand --coverage
forge fmt --root contracts --check
forge build --root contracts
forge test --root contracts -vvv
git diff --check
```

## Project structure

```text
spec/                         approved map, shared requirements and module specifications
mobile/src/app/               Expo Router screens
mobile/src/features/<id>/     feature UI, state and colocated *.test.ts(x)
mobile/modules/radio/         Kotlin radio adapter and Android tests
backend/src/modules/<id>/     domain, API, repository and worker code
backend/src/platform/         config, sessions, database, outbox, clocks, RPC
backend/migrations/           ordered SQL migrations
backend/tests/                integration tests named for each module
contracts/{src,test,script}/  Solidity contracts, Foundry tests and deployment
fixtures/                     synthetic devices, H3 cells and proof vectors
e2e/                          Android journeys and cross-system fixtures
docs/                         later setup guide, threat model and demo evidence
compose.yaml                  local PostgreSQL
```

Use the map ID verbatim for mobile paths. Convert hyphens to underscores for Rust module and test names. Each module spec inherits these commands, structure, code style, tests and boundaries. Its focused test command names a required future integration target.

## Code style

Use rustfmt, typed errors and snake_case in Rust, strict TypeScript with camelCase variables and PascalCase components, and forge fmt with Solidity custom errors and explicit visibility. Keep transport conversion at the boundary. Use exhaustive states. For example, distinguish a completed test from missing evidence before rendering it.

```ts
type Result =
  | { kind: "measured"; downloadKbps: number }
  | { kind: "no_service" }
  | { kind: "inconclusive"; reason: string }

function downloadLabel(result: Result): string {
  switch (result.kind) {
    case "measured":
      return `${(result.downloadKbps / 1000).toFixed(1)} Mbps`
    case "no_service":
      return "No service observed"
    case "inconclusive":
      return result.reason
  }
}
```

## Testing strategy

Run the shared checks above before commits affecting the corresponding code. Use Rust unit/property tests with deterministic clocks, SQLx integration tests on fresh PostgreSQL, Jest with jest-expo and React Native Testing Library, native device tests, Maestro journeys and Foundry unit, fuzz and invariant tests. Require at least 80% line coverage of authored mobile and Rust domain logic, every specified state transition and denial case covered, and at least eight distinct contract tests across roles, events, valid calls and reverts. Report coverage separately for each layer. Test on two physical Android models including one dual-SIM phone, with real cellular, Wi-Fi, airplane mode, low battery and app termination. Use synthetic evidence for repeatable group tests and clearly separate it from pilot data.

## Boundaries

- **Always** validate untrusted inputs, recheck permissions, test negative paths, bound data usage, use synthetic fixtures and keep releases reproducible.
- **Ask first** before changing reward policy, privacy thresholds, retention, collection permissions, chain target, public schema, paid dependencies or any live deployment.
- **Never** publish raw locations or private receipts, sell individual data, upload private keys, handle seed phrases, use real funds, treat absent data as coverage failure or bypass a failing test.

## End-to-end success criteria

| ID | Scenario and observable result |
| --- | --- |
| E1 | A fresh install denies location and opens the free map. No samples or wallet requests occur. The same device can later opt in, pause and erase queued data. |
| E2 | Two independent phones capture matching offline no-service observations in one eligible cell. A retry produces one record per phone. After corroboration both show verified, yet the map withholds the two-person group. |
| E3 | Five independent contributors in the same publishable slice provide corroborated no-service evidence. The release shows a dead zone. A neighboring cell with no evidence remains unknown. Time, context and carrier filters never expose a group below threshold. |
| E4 | A valid capture predates offer closure and is confirmed later. History shows exactly one base credit and one eligible bonus. Changing the receipt breaks verification. Replaying the outbox and payout call never pays twice. |
| E5 | A buyer purchases an eligible area in simulation, exports the exact released figures and fails to fetch a different area. One order produces one revenue pool. Paid and free surfaces agree for identical slices. |
| E6 | With the RPC offline, submissions, aggregation and the free map continue. After recovery, prove inclusion and reconcile transfers against events and balances. Record chain ID, deployment addresses, explorer links and transaction hashes for a testnet run before calling the pilot chain-ready. |
| E7 | Delete a contributor and run cleanup. The app loses access, the private evidence disappears, old public totals and contract roots remain unchanged and no new link between a wallet and a location appears. |

### Worked pilot example

Use five synthetic enrolled accounts and five installations, one active offer, one carrier and one cell. Each phone records no service during the same evening band with unknown context. Use the same capture week and independent qualifying pairs. Sync the fifth reading after the offer closes but within 48 hours. After all five verify, the next release shows five eligible service observations, 100% failure and no speed median. A neighboring empty cell stays gray. The five contributors earn 15 test SGP in total.

A buyer simulates one PHP 500 purchase of that area and week after publication. These five are the only contributors there. The revenue pool is 20 test SGP, so each receives 4 more. With one linked test wallet per person and all proof batches confirmed, cumulative confirmed transfers must total 35 SGP across five wallets, or 7 each. Repeat the sync, order confirmation and transaction reconciliation. All counts and balances stay unchanged.

Pilot evaluation compares the fraction of eligible cells with publishable evidence, time to first corroboration, carrier and time coverage, and data consumed per contributor over successive weeks. Present sampling gaps alongside any improvement. A demo with fixtures does not count as field coverage.

## Out of scope (deferred)

iOS awaits a separate radio capability assessment. Live billing, cash-out, exchange listings, mainnet transfers and token market design await financial and operational review. Nationwide rollout, a separate buyer website, automated indoor inference, official-map overlays and regulatory certification require evidence beyond this pilot.

## Open questions

1. Which pilot cells and carrier aliases should be enabled for the first field test?
2. Are the proposed privacy, retention, background budget and matching thresholds appropriate after device and field checks?
3. Who will control the test treasury, review flags and confirm the active peaqEVM test environment? Are the illustrative prices and reward split suitable for the demo?

The [Sagapps presentation](https://www.canva.com/design/DAHbzb7TQnU/Fp77YAfzkkot0_SXBK3xpA/edit) informs the audience, manual context labels and off-chain location boundary. The project brief and approved map govern scope.
