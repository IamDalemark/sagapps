# Sagapps V1 implementation plan

**Awaiting plan review** · [Approved specification](../spec/SPEC.md) · [Module dependencies](../spec/capability-map.md) · [Milestone checklist](todo.md)

Build one complete demonstration around five synthetic phones in one cell. Start with evidence a contributor can collect and control. Show that a group of two stays private, then that five produce a defensible map and buyer report. Finally, demonstrate 35 test SGP paid exactly once across the five wallets. Keep the demo dataset isolated from any field readings.

The requirements at `ba244f7` govern this plan. The seven stages follow the approved module map. Preparation and release checks surround those stages. The work below is proposed and no implementation checks have run yet.

## System design

| Component | Role and integration point |
| --- | --- |
| Android Expo development build | Expo Router screens call the Rust API. The Kotlin adapter captures radio state, converts position to an H3 cell locally and hands a signed observation to the encrypted queue. A separate wallet app signs ownership challenges. |
| Rust monolith | One binary hosts Axum routes, probes, domain modules, scheduled processing and chain reconciliation. Wire typed provider interfaces at startup. Keep decisions in the owning module and network waits outside database transactions. |
| PostgreSQL | Separate ownership of tables within one database. Apply ordered SQLx migrations. Commit a domain change and its outbox record together. Deduplicate by event ID and business key. Test process restarts against a real database. |
| Publication | Coverage owns the frozen release and digest. Mapbox overlays and buyer exports consume the same filtered results. Operator-controlled catalog entries enable simulated sales of published areas only. |
| peaqEVM | Use local Anvil first. The registry holds verified batch commitments. The test token and distributor settle reserved earnings. Rust monitors receipts and records finalized outcomes. A chain outage cannot block measurement or publication. |

### Parallel work and dependencies

The long sequence is `identity → measurements → verification → coverage → bounties → rewards → settlement`. The following branches can advance independently when their listed providers are ready.

- `buyer-access` can use a synthetic catalog while measurement work proceeds. It joins `coverage` for reports and supplies revenue events to rewards.
- `proofs` and `coverage` can consume the same verified fixtures independently. Only settlement needs confirmed registry writes. Screens can show pending proof status earlier.
- `reports` can proceed alongside `bounties`. Join the public map and reports on the same release fixture before accepting their comparisons.
- `public-map` and `rewards` can proceed together once their providers are ready. A slow wallet integration should leave the free map usable.

Numbered stages show the earliest planned integration point. Unrelated work need not wait for the entire preceding row. Shared fixture schemas, API types and migration numbering must be agreed before parallel edits. A test double can support development, but the checkpoint uses its real provider wherever that provider has been built.

## Preparation · prove the development environment

Establish the repository layout and locked toolchains from the [project specification](../spec/SPEC.md#project-structure). Confirm an Expo native build can open on Android, load the Mapbox module and talk to a local Rust endpoint. Check the radio adapter can distinguish missing readings from missing service on target hardware before investing in the full capture flow. Use synthetic measurements for repeatable tests.

Boot disposable PostgreSQL, apply migrations from empty and verify isolation from application data. Prove one transactional outbox write survives a worker restart. Compile a local Solidity test and connect to Anvil with test-only credentials. Keep signing material outside the repository.

**Checkpoint** · Record resolved versions and reproduction commands. Verify an Android and Rust fixture agree on H3 cell and parent, canonical JSON digest and Manila week boundary. Set up controlled clocks, separate application and test databases, and the five-account fixture. Identify device-specific gaps before counting field results.

## Seven integration stages

### 1 · Let a contributor control collection

[identity](../spec/SPEC-identity.md) owns enrollment, authentication, session rotation, installation registration, versioned consent, buyer roles and optional wallet links. Connect registration, Settings and a guest entry screen to the real access checks. Establish revocation and deletion events that each later module will consume.

**Checkpoint** · A guest can refuse permissions. An enrolled user can opt in, pause and sign out. Reject a stale consent revision, a reused session token, a replayed wallet challenge and a self-granted buyer role. Inspect logs for sensitive values. Complete E1 after the real map arrives.

### 2 · Capture offline evidence and simulate a buyer order

**Contributor branch.** [measurements](../spec/SPEC-measurements.md) connects the native adapter, data budget, short probes, signed queue, ingestion and owner history. Start with manual measurement and offline sync, then use the same capture path for the foreground service with an explicit stop action.

**Buyer branch.** [buyer-access](../spec/SPEC-buyer-access.md) connects a server quote to simulated confirmation, an expiring entitlement and a single revenue event. Use the configured release catalog. Preserve the reference week for revenue attribution.

**Checkpoint** · Replay a reconnect after a lost response. One reading appears, with no precise coordinates. Check Wi-Fi, airplane mode, disabled SIM, route change, probe failure, battery limits, process termination and consent withdrawal. Race two confirmations and verify a single grant and revenue event. Deny unsupported areas at checkout and confirmation.

### 3 · Explain a verification decision

[verification](../spec/SPEC-verification.md) consumes accepted observations, checks independent peers, tracks the field mask, expires unmatched evidence and gives the contributor a reason for each state. Keep operator review separate from the independent match requirement.

**Checkpoint** · Deliver the same two signed no-service readings in both orders. Verify each once. A shared installation or shared account cannot form the pair. Advance the clock to exercise late arrivals, the 72-hour deadline and flagged items. Retain this two-person case for E2.

### 4 · Publish protected figures and prove inclusion

**Publication branch.** [coverage](../spec/SPEC-coverage.md) builds fixed weekly slices after due decisions finish. Freeze one digest per release. Test the empty, two-person, four-person and five-person cases before exposing public data.

**Proof branch.** [proofs](../spec/SPEC-proofs.md) freezes daily batches, writes the registry on Anvil and supplies owner-only receipts. Share known vectors across TypeScript, Rust and Solidity. Preserve the opaque evidence handle through private data expiry.

**Checkpoint** · A four-person slice reveals no value or count. Five matching failures yield 100% observed failure and no speed median. Reordered inputs reproduce the digest. A changed receipt fails verification. Simulate a lost registry response and confirm only one anchor. Check the public response and contract events for identifying fields.

### 5 · Reward scarce locations and deliver buyer evidence

[bounties](../spec/SPEC-bounties.md) publishes funded offers and evaluates each verified reading against historical terms. [reports](../spec/SPEC-reports.md) connects real releases to operator catalog approval, checkout, comparison tables and CSV. Use an empty pilot baseline to exercise the first offer.

**Checkpoint** · Capture before close and sync after close. A roster member keeps one bonus, while a capture exactly at close gets none. Race two matches and check the budget. Confirm a report has only jointly comparable cells, suppresses small groups and rejects an expired or foreign grant even after export generation.

### 6 · Show the free map and account for earned SGP

[public-map](../spec/SPEC-public-map.md) replaces the guest entry placeholder with Mapbox, an accessible list and separate offer markers. [rewards](../spec/SPEC-rewards.md) consumes verified facts, bonus decisions and purchase events. Present open and reserved balances in Earnings. Treat missing wallet, pending proof and missing funding as separate states.

**Checkpoint** · Run E1–E3 and E5 against real providers. Compare every public and paid metric for identical filters. Verify rapid filter changes, stale cache and the specified overlay performance target. Replay bonus and revenue events out of order. Check 15 SGP from five qualifying readings plus 20 SGP from one order, with no transfer marked paid yet.

### 7 · Settle, reconcile and erase

[settlement](../spec/SPEC-settlement.md) joins current wallet versions, confirmed evidence and reserved credits. Open a funded distribution, relay exact payouts and reconcile events with the ledger. Exercise key roles, the pause mechanism, transaction retry and recovery after an interrupted broadcast.

**Checkpoint** · Complete E4, local E6 and E7. Verify five final wallet increases of 7,000,000 micro-SGP each across all payments. Replay the whole sequence. Totals stay fixed. Remove a pre-confirmation block, change a wallet before opening and delete an account with a transaction in flight. Confirm the affected balances and retention rules independently.

## Verification and release evidence

Use the [shared command set](../spec/SPEC.md#commands) and each module's focused test command once targets exist. Run affected checks before each incremental commit. At integration, run all suites against a clean checkout. Follow the [testing strategy](../spec/SPEC.md#testing-strategy) for domain coverage, denial paths, contract tests and physical devices. Keep redacted evidence in `docs/` with the revision, fixture version, policy version, environment and measured results.

| Scenario | Earliest complete check | Evidence to retain |
| --- | --- | --- |
| E1 | Stage 6 | Fresh-install denial, opt-in and pause journey with an empty queue afterwards |
| E2 | Stage 6 | Two unique decisions after sync retry and a public result indistinguishable from no evidence |
| E3 | Stage 6 | Five-member dead zone next to an unknown cell, including filter and suppression checks |
| E4 | Stage 7 | Capture and closing times, one bonus, receipt tamper rejection and unchanged balances on replay |
| E5 | Stage 6 | Export digest, corresponding map figures, denied area request and one revenue pool |
| E6 | Stage 7 locally, then authorized testnet | Continued collection during RPC failure, recovery log, chain ID, addresses, explorer links and confirmed transaction hashes |
| E7 | Stage 7 | Purge and restore checks, revoked access, unchanged aggregate digest and registry root |

### Risks and decisions before field use

| Risk | Mitigation and decision point |
| --- | --- |
| Native API gaps or interrupted background service | Validate two Android models including dual SIM. Keep missing values explicit. Document unsupported combinations and reassess only the affected capture path. |
| Sparse data or accidental disclosure | Measure time to corroboration and suppressed groups. Keep the approved limits intact. Review thresholds with the project owner before any adjustment. |
| Delayed publication or outbox replay | Delay catalog activation, test restart at each transaction boundary and compare event IDs, business keys and release digests after recovery. |
| Incorrect payout or unresolved chain state | Pause affected transfers, reconcile on-chain state and ledger holds, and continue nonfinancial features. Never retry under a fresh payout ID to resolve uncertainty. |
| Pilot inputs unavailable | Use synthetic fixtures locally. Before enrollment, confirm the field cells, carrier aliases, device coverage, review roster, mail service, probe endpoint and approved budget. |
| Public test network unavailable or changed | Verify the peaqEVM endpoint, chain identity, EVM compatibility, explorer, test funds, role holders and finality behavior. Keep Anvil evidence labeled local. Obtain approval before any public deployment. |

For release review, present local reproducibility, separate physical device observations and testnet evidence. Keep any missing category explicitly pending. Exclude real payments, cash-out and mainnet operations throughout V1.

## Review decision

Approve the order, parallel branches and verification checkpoints, or identify a change. After approval, break these milestones into session-sized tasks in the checklist with acceptance criteria, affected files and verification commands.
