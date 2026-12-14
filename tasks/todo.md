# Sagapps V1 development tasks

**Approved 13 December 2026 at `baf3a02`** · [Approved plan](plan.md) · [Specification](../spec/SPEC.md) · [Module map](../spec/capability-map.md)

The 100 tasks below cover preparation, the 11 modules, integration and pilot review. Each checkbox is one development session. Start with P01. Finish the listed prerequisites first. Independent branches may progress together. Coordinate edits to shared files, especially route registration and migration numbering. Each provider owns its data, integration tests and API registration.

Use the paths below relative to the repository root. They describe future files, including test targets. In P14 the OpenZeppelin path is a pinned Git submodule entry. Run each verification from the root with the [specified local environment](../spec/SPEC.md#commands). Each focused command must discover the new tests and exercise the acceptance conditions. For device checks record the model, Android version and observed result. Keep evidence synthetic or redacted.

Write the failing test or reproduction first, then implement and run the focused check plus the shared checks for affected layers. Tick only after verification. Commit each completed task with its ID, the checklist change and supporting tests. Split work that grows beyond five implementation or test files. Keep a blocked check open with its reason. External deployment requires separate approval.

| First task | Scope | Tasks |
| --- | --- | ---: |
| [P01](#p01-preparation) | Preparation | 14 |
| [I01](#i01-stage-1-identity-and-consent) | Stage 1 · Identity and consent | 10 |
| [M01](#m01-stage-2-mobile-measurements) | Stage 2 · Mobile measurements | 12 |
| [B01](#b01-stage-2-buyer-access) | Stage 2 · Buyer access | 4 |
| [V01](#v01-stage-3-verification) | Stage 3 · Verification | 5 |
| [C01](#c01-stage-4-coverage) | Stage 4 · Coverage | 4 |
| [H01](#h01-stage-4-proofs) | Stage 4 · Proofs | 7 |
| [G01](#g01-stage-5-gap-bounties) | Stage 5 · Gap bounties | 3 |
| [R01](#r01-stage-5-buyer-reports) | Stage 5 · Buyer reports | 5 |
| [A01](#a01-stage-6-public-map) | Stage 6 · Public map | 6 |
| [L01](#l01-stage-6-rewards) | Stage 6 · Rewards | 6 |
| [J01](#j01-stage-6-integrated-journeys) | Stage 6 · Integrated journeys | 3 |
| [S01](#s01-stage-7-settlement) | Stage 7 · Settlement | 11 |
| [D01](#d01-stage-7-erasure-and-operations) | Stage 7 · Erasure and operations | 5 |
| [Q01](#q01-pilot-review-and-release-evidence) | Pilot review and release evidence | 5 |

## End-to-end review

Use these checkpoints to review the [seven acceptance scenarios](../spec/SPEC.md#end-to-end-success-criteria). Each row identifies the tasks that collect evidence for the result.

| Scenario | Verification tasks | Expected result |
| --- | --- | --- |
| E1 · Consent | [J01](#j01-stage-6-integrated-journeys) | Guest browsing works without location. Pause clears queued work. |
| E2 · Offline evidence | [J01](#j01-stage-6-integrated-journeys) | Two contributors verify once each and remain below publication threshold. |
| E3 · Coverage | [J02](#j01-stage-6-integrated-journeys) | Five corroborated failures publish a dead zone. An empty neighbor stays unknown. |
| E4 · Incentives | [G02](#g01-stage-5-gap-bounties), [H07](#h01-stage-4-proofs), [S11](#s01-stage-7-settlement) | Late sync preserves one eligible bonus. A tampered receipt fails. Replays leave balances unchanged. |
| E5 · Buyer reports | [J03](#j01-stage-6-integrated-journeys) | Map and export agree. One order funds one pool and grants only the selected scope. |
| E6 · Chain recovery | [S11](#s01-stage-7-settlement), [Q04](#q01-pilot-review-and-release-evidence) | Keep local recovery evidence separate from the authorized public testnet run. |
| E7 · Erasure | [D04](#d01-stage-7-erasure-and-operations) | Restoring a backup cannot reinstate deleted private data. Published aggregates and commitments remain stable. |

## P01 Preparation

- [x] **P01 · Define local configuration and safety checks**
  - Prerequisites · None
  - Acceptance · The example environment distinguishes local, synthetic and field data, documents prerequisites and contains no credentials. Git ignores actual secrets, generated keys and deployment manifests.
  - Verify · Run `git check-ignore .env contracts/deployments/local.json` and inspect the example for secret values.
  - Files · `.gitignore`, `.env.example`, `docs/development.md`

- [x] **P02 · Boot the Rust service**
  - Prerequisites · P01
  - Acceptance · A first Cargo build creates the lockfile. The locked Axum binary supports the serve command and a health response. Compilation covers the library and binary.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test health`
  - Files · `backend/Cargo.toml`, `backend/Cargo.lock`, `backend/src/main.rs`, `backend/src/lib.rs`, `backend/tests/health.rs`

- [x] **P03 · Isolate PostgreSQL test runs**
  - Prerequisites · P02
  - Acceptance · PostgreSQL 17 becomes healthy. A fresh migration succeeds. The test harness refuses the application database and rolls back fixture changes.
  - Verify · Run `docker compose up -d --wait db` then `cargo test --manifest-path backend/Cargo.toml --locked --test database`.
  - Files · `compose.yaml`, `backend/migrations/0001_platform.sql`, `backend/tests/support/mod.rs`, `backend/tests/database.rs`, `docs/development.md`

- [x] **P04 · Add shared request handling**
  - Prerequisites · P03
  - Acceptance · The /v1 router validates versioned input, caps result pages, emits stable errors and request IDs and redacts credentials, payloads, IPs and locations.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test http`
  - Files · `backend/src/lib.rs`, `backend/src/platform/mod.rs`, `backend/src/platform/http.rs`, `backend/src/platform/telemetry.rs`, `backend/tests/http.rs`

- [x] **P05 · Persist request retries**
  - Prerequisites · P04
  - Acceptance · Matching caller and digest recover one result after reauthorization. Conflicting bodies fail with 409. Credentials and exports bypass response caching. Seven-day expiry preserves business uniqueness.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test idempotency`
  - Files · `backend/migrations/0002_requests.sql`, `backend/src/platform/mod.rs`, `backend/src/platform/idempotency.rs`, `backend/src/platform/http.rs`, `backend/tests/idempotency.rs`

- [x] **P06 · Make domain events durable**
  - Prerequisites · P05
  - Acceptance · Writes and outbox events commit atomically. An expired lease recovers on restart, consumer checkpoints suppress duplicate effects and five failures surface a replayable alert.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test outbox`
  - Files · `backend/migrations/0003_outbox.sql`, `backend/src/platform/mod.rs`, `backend/src/platform/outbox.rs`, `backend/src/main.rs`, `backend/tests/outbox.rs`

- [x] **P07 · Set up the policy clock and fixture cohort**
  - Prerequisites · P06
  - Acceptance · Versioned policy, allowed cells, carrier aliases and a controllable clock drive a five-installation synthetic cohort. Field mode refuses synthetic fixtures.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test policy`
  - Files · `backend/src/platform/mod.rs`, `backend/src/platform/policy.rs`, `fixtures/pilot.json`, `fixtures/boundaries.json`, `backend/tests/policy.rs`

- [x] **P08 · Scaffold an Expo development build**
  - Prerequisites · P01
  - Acceptance · Install the compatible Expo, Router, native, lint and test dependencies with a lockfile. The Android app boots to a guest shell without requesting location.
  - Verify · Run `npm ci --prefix mobile` then `npm --prefix mobile run android -- --device` and inspect first launch.
  - Files · `mobile/package.json`, `mobile/package-lock.json`, `mobile/app.config.ts`, `mobile/src/app/_layout.tsx`, `mobile/src/app/index.tsx`

- [x] **P09 · Wire mobile test and lint commands**
  - Prerequisites · P08
  - Acceptance · Strict type checking, Jest with Expo and linting include the guest route. The screen renders without account or permission prompts.
  - Verify · Run `npm --prefix mobile run typecheck`, `npm --prefix mobile run lint` and `npm --prefix mobile test -- --runInBand`.
  - Files · `mobile/tsconfig.json`, `mobile/eslint.config.js`, `mobile/jest.config.js`, `mobile/package.json`, `mobile/src/app.test.tsx`

- [ ] **P10 · Verify native connectivity**
  - Prerequisites · P09, P04
  - Acceptance · The Android build loads Mapbox and can reach the Rust health endpoint over HTTPS. Missing configuration presents a safe error. No private credentials enter the bundle.
  - Verify · Run `npm --prefix mobile run android -- --device` with and without local configuration. Confirm the two states and the redacted server log.
  - Files · `mobile/src/app/index.tsx`, `mobile/src/api.ts`, `mobile/src/api.test.ts`, `mobile/app.config.ts`, `docs/development.md`

- [x] **P11 · Register the Kotlin radio module**
  - Prerequisites · P10
  - Acceptance · An Expo development build loads the local adapter. A device without radio permission returns an unavailable state without a crash or collection.
  - Verify · Rebuild with `npm --prefix mobile run android -- --device` and exercise allowed and denied native calls.
  - Files · `mobile/modules/radio/expo-module.config.json`, `mobile/modules/radio/android/build.gradle`, `mobile/modules/radio/android/src/main/java/expo/modules/radio/RadioModule.kt`, `mobile/modules/radio/index.ts`, `mobile/app.config.ts`

- [ ] **P12 · Check radio feasibility on hardware**
  - Prerequisites · P11
  - Acceptance · A diagnostic distinguishes disabled data, unknown signal and an actual no-service state. Record differences across two devices including dual SIM without retaining locations or subscriber IDs.
  - Verify · Compare native outputs with device settings on both models under cellular, Wi-Fi and airplane mode. Mark unavailable observations explicitly.
  - Files · `mobile/modules/radio/android/src/main/java/expo/modules/radio/RadioModule.kt`, `mobile/modules/radio/android/src/main/java/expo/modules/radio/RadioState.kt`, `mobile/modules/radio/index.ts`, `docs/device-matrix.md`

- [x] **P13 · Share boundary vectors**
  - Prerequisites · P07, P10
  - Acceptance · Rust and Android agree on H3 cell and parent, canonical JSON digest and the Sunday 16:00 UTC Manila week transition. Include null fields and leading zeros.
  - Verify · Run `cargo test --manifest-path backend/Cargo.toml --locked --test policy` and `npm --prefix mobile test -- --runInBand boundaries` against the same vectors.
  - Files · `fixtures/boundaries.json`, `backend/src/platform/policy.rs`, `backend/tests/policy.rs`, `mobile/src/boundaries.ts`, `mobile/src/boundaries.test.ts`

- [x] **P14 · Prove local contract tooling**
  - Prerequisites · P01
  - Acceptance · Pin the local compiler and document Foundry requirements in the config. Pinned Solidity and OpenZeppelin dependencies compile for the specified EVM target. Local chain reports 31337 and a test rejects a wrong chain.
  - Verify · Run `forge test --root contracts --match-contract EnvironmentTest -vvv`. Start `anvil --chain-id 31337` and run `cast chain-id --rpc-url http://127.0.0.1:8545`.
  - Files · `contracts/foundry.toml`, `contracts/remappings.txt`, `contracts/test/Environment.t.sol`, `.gitmodules`, `contracts/lib/openzeppelin-contracts`

## I01 Stage 1 Identity and consent

Apply the [identity](../spec/SPEC-identity.md) specification, including its success criteria and boundaries.

- [x] **I01 · Register and verify an account**
  - Prerequisites · P13, P06
  - Acceptance · Module routing and a local mail sink support normalized addresses, password hashing, expiring single-use codes, rate limits and generic recovery responses.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test identity`
  - Files · `backend/migrations/0101_accounts.sql`, `backend/src/lib.rs`, `backend/src/modules/identity/mod.rs`, `backend/src/modules/identity/registration.rs`, `backend/tests/identity.rs`

- [x] **I02 · Rotate sessions**
  - Prerequisites · I01
  - Acceptance · Login, refresh, reset and logout enforce token lifetimes. Reusing a rotated token revokes its family. Only digests persist.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test identity`
  - Files · `backend/migrations/0102_sessions.sql`, `backend/src/modules/identity/mod.rs`, `backend/src/modules/identity/sessions.rs`, `backend/src/platform/http.rs`, `backend/tests/identity.rs`

- [x] **I03 · Enforce roles and enrollment**
  - Prerequisites · I02
  - Acceptance · A seeded operator grants buyer or pilot access with an audit record. Self-grants, cross-account access and a 101st simultaneous collector fail.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test identity`
  - Files · `backend/migrations/0103_grants.sql`, `backend/src/modules/identity/mod.rs`, `backend/src/modules/identity/roles.rs`, `backend/src/platform/http.rs`, `backend/tests/identity.rs`

- [x] **I04 · Bind installations and consent revisions**
  - Prerequisites · I03
  - Acceptance · Installation registration and independent manual, background and probe settings default off. A stale revision fails after revocation and re-enrollment. Consent changes emit once.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test identity`
  - Files · `backend/migrations/0104_consent.sql`, `backend/src/modules/identity/mod.rs`, `backend/src/modules/identity/consent.rs`, `backend/tests/identity.rs`

- [x] **I05 · Verify wallet ownership**
  - Prerequisites · I04
  - Acceptance · A reauthenticated owner links or unlinks an external test wallet. Reject reused, expired, wrong-domain, wrong-chain and duplicate wallet signatures. Version and emit changes.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test identity`
  - Files · `backend/migrations/0105_wallets.sql`, `backend/src/modules/identity/mod.rs`, `backend/src/modules/identity/wallet.rs`, `backend/tests/identity.rs`

- [x] **I06 · Dispatch account erasure**
  - Prerequisites · I05
  - Acceptance · Reauthentication and confirmation revoke sessions immediately. Cleanup dispatch is retryable. Identity mappings disappear within 24 hours and tombstones survive restore.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test identity`
  - Files · `backend/migrations/0106_erasure.sql`, `backend/src/modules/identity/mod.rs`, `backend/src/modules/identity/erasure.rs`, `backend/src/platform/outbox.rs`, `backend/tests/identity.rs`

- [x] **I07 · Connect mobile sign-in**
  - Prerequisites · I02, P10
  - Acceptance · Guest access stays available. Registration, verification, login and logout use the real API. SecureStore rotates credentials and clears them on expiry.
  - Verify · `npm --prefix mobile test -- --runInBand session`
  - Files · `mobile/src/app/account.tsx`, `mobile/src/features/identity/Session.tsx`, `mobile/src/features/identity/session.test.tsx`, `mobile/src/api.ts`, `mobile/src/app/_layout.tsx`

- [x] **I08 · Create a device signing identity**
  - Prerequisites · I04, I07, P12
  - Acceptance · A random Android Keystore key registers once per installation. Payload signing returns no private key. Reinstallation uses a new identity.
  - Verify · Run `npm --prefix mobile test -- --runInBand installation` and rebuild on Android. Check a signature before and after reinstall.
  - Files · `mobile/modules/radio/android/src/main/java/expo/modules/radio/RadioModule.kt`, `mobile/modules/radio/android/src/main/java/expo/modules/radio/InstallationKey.kt`, `mobile/modules/radio/index.ts`, `mobile/src/features/identity/installation.ts`, `mobile/src/features/identity/installation.test.ts`

- [x] **I09 · Expose consent and deletion controls**
  - Prerequisites · I06, I08
  - Acceptance · Settings shows collection purpose, costs, retention and erasure limits. Denial preserves guest access. Withdrawal disables work locally and syncs before further uploads.
  - Verify · `npm --prefix mobile test -- --runInBand consent`
  - Files · `mobile/src/app/settings.tsx`, `mobile/src/features/identity/Consent.tsx`, `mobile/src/features/identity/consent.test.tsx`, `mobile/src/features/identity/Session.tsx`, `mobile/src/app/_layout.tsx`

- [x] **I10 · Link a test wallet from Settings**
  - Prerequisites · I09
  - Acceptance · An external wallet signs only the current challenge. Reject a stale deep link, allow cancellation and explain public visibility before linking. Show only a masked address.
  - Verify · `maestro test e2e/wallet.yaml`
  - Files · `mobile/src/app/settings.tsx`, `mobile/src/features/identity/Wallet.tsx`, `mobile/src/features/identity/wallet.test.tsx`, `mobile/app.config.ts`, `e2e/wallet.yaml`

## M01 Stage 2 Mobile measurements

Apply the [measurements](../spec/SPEC-measurements.md) specification, including its success criteria and boundaries.

- [x] **M01 · Serve bounded cellular probes**
  - Prerequisites · I09, P13
  - Acceptance · Authenticated, rate-limited challenges bind an installation to one uncached session with three pings, download and upload. Persist timing, byte receipts and endpoint health without retaining payloads.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test measurements`
  - Files · `backend/migrations/0201_probes.sql`, `backend/src/lib.rs`, `backend/src/modules/measurements/mod.rs`, `backend/src/modules/measurements/probes.rs`, `backend/tests/measurements.rs`

- [x] **M02 · Accept signed observation batches**
  - Prerequisites · M01
  - Acceptance · Validate at most 20 items independently. Reject precise coordinates, unknown fields, invalid signatures, stale grants, unsupported units and captures outside the 48-hour or five-minute bounds.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test measurements`
  - Files · `backend/migrations/0202_readings.sql`, `backend/src/modules/measurements/mod.rs`, `backend/src/modules/measurements/ingest.rs`, `backend/src/modules/measurements/envelope.rs`, `backend/tests/measurements.rs`

- [x] **M03 · Deduplicate and expose owner history**
  - Prerequisites · M02
  - Acceptance · A replay after a dropped response returns one receipt. Changed digests or probe reuse conflict. Emit ReadingAccepted once and expose private paged history and evidence lookup.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test measurements`
  - Files · `backend/src/modules/measurements/mod.rs`, `backend/src/modules/measurements/ingest.rs`, `backend/src/modules/measurements/history.rs`, `backend/tests/measurements.rs`

- [x] **M04 · Select a valid radio and coarse cell**
  - Prerequisites · I09, P13
  - Acceptance · Reject ambiguous SIM, roaming, poor or stale fixes, disabled data and noncellular probes. Store only cell and accuracy. Fresh LTE and NR metrics stay distinct. Stale values become null.
  - Verify · `npm --prefix mobile test -- --runInBand capture`
  - Files · `mobile/modules/radio/android/src/main/java/expo/modules/radio/RadioState.kt`, `mobile/modules/radio/android/src/main/java/expo/modules/radio/RadioModule.kt`, `mobile/src/features/measurements/capture.ts`, `mobile/src/features/measurements/capture.test.ts`, `mobile/modules/radio/index.ts`

- [x] **M05 · Recognize offline evidence**
  - Prerequisites · M04
  - Acceptance · Two qualifying out-of-service observations in one cell at least 30 seconds apart produce a candidate. Airplane mode, route changes, timeout and unknown operator never do.
  - Verify · `npm --prefix mobile test -- --runInBand offline`
  - Files · `mobile/src/features/measurements/capture.ts`, `mobile/src/features/measurements/offline.ts`, `mobile/src/features/measurements/offline.test.ts`

- [x] **M06 · Enforce the data budget**
  - Prerequisites · M05
  - Acceptance · Reserve bytes before probing, retain interrupted reservations across restarts, enforce the 5 MiB Manila daily limit and the automatic count and spacing caps. Low battery and power saver suppress work.
  - Verify · `npm --prefix mobile test -- --runInBand budget`
  - Files · `mobile/src/features/measurements/budget.ts`, `mobile/src/features/measurements/budget.test.ts`, `mobile/src/features/measurements/capture.ts`

- [x] **M07 · Measure short active tests**
  - Prerequisites · M01, M06
  - Acceptance · The three-ping median and server-confirmed byte counts produce decimal kbps. The 524288-byte example yields 4096 kbps. Abort after 15 seconds or transport change.
  - Verify · `npm --prefix mobile test -- --runInBand probe`
  - Files · `mobile/src/features/measurements/probe.ts`, `mobile/src/features/measurements/probe.test.ts`, `mobile/src/features/measurements/capture.ts`, `mobile/src/api.ts`

- [x] **M08 · Protect the local queue**
  - Prerequisites · M07
  - Acceptance · Sign before enqueue, encrypt stored items and cap at 200 records and 48 hours. Preserve IDs and capture times. Purge on logout, erasure or consent withdrawal even offline.
  - Verify · `npm --prefix mobile test -- --runInBand queue`
  - Files · `mobile/src/features/measurements/queue.ts`, `mobile/src/features/measurements/queue.test.ts`, `mobile/src/features/measurements/capture.ts`, `mobile/src/features/identity/Session.tsx`, `mobile/src/features/identity/Consent.tsx`

- [x] **M09 · Sync with independent dispositions**
  - Prerequisites · M03, M08
  - Acceptance · Reconnect uploads oldest first with backoff and retained IDs. Only sync can use Wi-Fi. Partial failures retry eligible items and respect revocation before upload.
  - Verify · `npm --prefix mobile test -- --runInBand sync`
  - Files · `mobile/src/features/measurements/sync.ts`, `mobile/src/features/measurements/sync.test.ts`, `mobile/src/features/measurements/queue.ts`, `mobile/src/api.ts`

- [x] **M10 · Deliver manual measurement and history**
  - Prerequisites · M09
  - Acceptance · Measure shows optional context, projected cost and remaining budget. History separates queued, discarded and accepted readings. Reopening the app recovers pending sync.
  - Verify · `npm --prefix mobile test -- --runInBand manual`
  - Files · `mobile/src/app/measure.tsx`, `mobile/src/app/history.tsx`, `mobile/src/features/measurements/manual.test.tsx`, `mobile/src/app/_layout.tsx`, `mobile/src/features/measurements/capture.ts`

- [ ] **M11 · Run interruptible background collection**
  - Prerequisites · M10
  - Acceptance · Start only from an explicit opt-in with required permissions and a persistent stop action. The shared capture path enforces 30-minute spacing and separate automatic probe consent. Show last capture after termination.
  - Verify · Run `npm --prefix mobile test -- --runInBand background` and exercise stopping, force termination and relaunch on both Android models.
  - Files · `mobile/src/features/measurements/background.ts`, `mobile/src/features/measurements/background.test.ts`, `mobile/src/app/settings.tsx`, `mobile/src/app/_layout.tsx`, `mobile/app.config.ts`

- [ ] **M12 · Rehearse mobile failure cases**
  - Prerequisites · M11
  - Acceptance · The device matrix records no false outages on Wi-Fi, disabled SIM or airplane mode, no new probes after pause and one original reading after a dropped response. Inspect the queue for raw coordinates.
  - Verify · Run `maestro test e2e/measure.yaml` and compare on-device history with the isolated database and redacted logs.
  - Files · `e2e/measure.yaml`, `docs/device-matrix.md`, `fixtures/radio.json`

## B01 Stage 2 Buyer access

Apply the [buyer-access](../spec/SPEC-buyer-access.md) specification, including its success criteria and boundaries.

- [x] **B01 · Quote a catalog order**
  - Prerequisites · I03, P07
  - Acceptance · A buyer can quote an enabled area-week or area-pass at the server price. Unknown or disabled areas, unlisted reference weeks, expired quotes and client price overrides fail.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test buyer_access`
  - Files · `backend/migrations/0211_orders.sql`, `backend/src/lib.rs`, `backend/src/modules/buyer_access/mod.rs`, `backend/src/modules/buyer_access/catalog.rs`, `backend/tests/buyer_access.rs`

- [x] **B02 · Confirm an order atomically**
  - Prerequisites · B01
  - Acceptance · Two concurrent simulated confirmations create one terminal order, one grant and one RevenueRecorded event. Recheck catalog eligibility. Failed, foreign and duplicate active purchases grant nothing.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test buyer_access`
  - Files · `backend/migrations/0212_entitlements.sql`, `backend/src/modules/buyer_access/mod.rs`, `backend/src/modules/buyer_access/checkout.rs`, `backend/tests/buyer_access.rs`

- [x] **B03 · Authorize report scope**
  - Prerequisites · B02
  - Acceptance · An area-week grants one week. A pass grants released weeks in the selected area. Both expire at 30 days. Revocation blocks future access. History is owner-only and attribution remains stable.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test buyer_access`
  - Files · `backend/src/modules/buyer_access/mod.rs`, `backend/src/modules/buyer_access/access.rs`, `backend/src/modules/buyer_access/history.rs`, `backend/tests/buyer_access.rs`

- [x] **B04 · Show simulated checkout**
  - Prerequisites · B03, I07
  - Acceptance · Display test-only PHP pricing, allocation terms and quote expiry. Confirm, cancel or retry without entering payment credentials. Record one success after a lost response.
  - Verify · `npm --prefix mobile test -- --runInBand checkout`
  - Files · `mobile/src/features/buyer-access/Checkout.tsx`, `mobile/src/features/buyer-access/checkout.test.tsx`, `mobile/src/api.ts`

## V01 Stage 3 Verification

Apply the [verification](../spec/SPEC-verification.md) specification, including its success criteria and boundaries.

- [x] **V01 · Screen incoming observations**
  - Prerequisites · M03
  - Acceptance · Consume accepted evidence idempotently. Distinguish invalid shape, suspicious patterns and plausible slow results. Store a pending, flagged or rejected decision with a reason.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test verification`
  - Files · `backend/migrations/0301_decisions.sql`, `backend/src/lib.rs`, `backend/src/modules/verification/mod.rs`, `backend/src/modules/verification/screen.rs`, `backend/tests/verification.rs`

- [x] **V02 · Match independent participants**
  - Prerequisites · V01
  - Acceptance · Enforce separate accounts and installations plus carrier, cell, context, band and 24-hour limits. Match late evidence in either order. Test independent outages, successful probes and 15 versus 16 dB.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test verification`
  - Files · `backend/src/modules/verification/mod.rs`, `backend/src/modules/verification/matching.rs`, `backend/tests/verification.rs`

- [x] **V03 · Finalize a verified fact once**
  - Prerequisites · V02
  - Acceptance · Concurrent pair decisions freeze eligible fields and a random evidence handle. Emit one ReadingVerified per ID. Internal area-week queries return only verified inputs.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test verification`
  - Files · `backend/src/modules/verification/mod.rs`, `backend/src/modules/verification/facts.rs`, `backend/src/modules/verification/matching.rs`, `backend/tests/verification.rs`

- [x] **V04 · Resolve flags and deadlines**
  - Prerequisites · V03
  - Acceptance · Only authorized reviewers may clear or reject another owner’s flag with a reason and expected revision. No forced verification. Unresolved items expire after 72 hours. Incidents preserve originals.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test verification`
  - Files · `backend/src/modules/verification/mod.rs`, `backend/src/modules/verification/review.rs`, `backend/src/modules/verification/expiry.rs`, `backend/src/platform/outbox.rs`, `backend/tests/verification.rs`

- [x] **V05 · Explain decisions in History**
  - Prerequisites · V04, M10
  - Acceptance · The owner sees status, fields, deadline and reason without peer details. Replaying the two-phone fixture in reverse order leaves one decision per ID and the same field masks.
  - Verify · Run `cargo test --manifest-path backend/Cargo.toml --locked --test verification` and `npm --prefix mobile test -- --runInBand decision`.
  - Files · `backend/src/modules/verification/mod.rs`, `backend/tests/verification.rs`, `mobile/src/app/history.tsx`, `mobile/src/features/verification/Decision.tsx`, `mobile/src/features/verification/decision.test.tsx`

## C01 Stage 4 Coverage

Apply the [coverage](../spec/SPEC-coverage.md) specification, including its success criteria and boundaries.

- [x] **C01 · Reduce one observation per person and metric**
  - Prerequisites · V04
  - Acceptance · Bucket by Manila week, band, cell, carrier and context. Repeated tests from one installation cannot dominate. Choose earliest then smallest ID per the specified modality.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test coverage`
  - Files · `backend/src/lib.rs`, `backend/src/modules/coverage/mod.rs`, `backend/src/modules/coverage/slices.rs`, `backend/tests/coverage.rs`

- [x] **C02 · Suppress sparse slices**
  - Prerequisites · C01
  - Acceptance · Empty, two-person and four-person groups expose identical unknown results. Five failures show 100% with no speed. Check exact 20% and 80% thresholds and separate signal types.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test coverage`
  - Files · `backend/src/modules/coverage/mod.rs`, `backend/src/modules/coverage/metrics.rs`, `fixtures/coverage.json`, `backend/tests/coverage.rs`

- [x] **C03 · Restrict broader views to published slices**
  - Prerequisites · C02
  - Acceptance · Reproduce median-of-medians and summed failure ratios without revealing a hidden subgroup by subtraction. Provide released cells, area summaries and internal gap classification.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test coverage`
  - Files · `backend/src/modules/coverage/mod.rs`, `backend/src/modules/coverage/query.rs`, `backend/src/modules/coverage/gaps.rs`, `backend/tests/coverage.rs`

- [x] **C04 · Freeze weekly releases**
  - Prerequisites · C03
  - Acceptance · Thursday 01:00 Manila publication waits for outstanding decisions. Sorting makes digests stable across retries. Quarantine blocks access, delays raise an alert and public data excludes private gap counts.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test coverage`
  - Files · `backend/src/modules/coverage/mod.rs`, `backend/src/modules/coverage/release.rs`, `backend/src/platform/outbox.rs`, `backend/tests/coverage.rs`

## H01 Stage 4 Proofs

Apply the [proofs](../spec/SPEC-proofs.md) specification, including its success criteria and boundaries.

- [x] **H01 · Implement the registry on Anvil**
  - Prerequisites · V03, P14
  - Acceptance · Only the publisher anchors a nonzero root once. Reads remain public. Unauthorized writes, reuse and zero inputs revert. Assert role and BatchAnchored events.
  - Verify · `forge test --root contracts --match-contract BatchRegistryTest -vvv`
  - Files · `contracts/src/BatchRegistry.sol`, `contracts/test/BatchRegistry.t.sol`, `contracts/script/Deploy.s.sol`

- [x] **H02 · Create shared receipt vectors**
  - Prerequisites · H01
  - Acceptance · Solidity and Rust agree on ABI encoding, double hashing, lexicographic pair order and odd-leaf promotion for 1, 2, 3 and 5 leaves. Mutations fail.
  - Verify · Run `forge test --root contracts --match-contract BatchRegistryTest -vvv` and `cargo test --manifest-path backend/Cargo.toml --locked --test proofs`.
  - Files · `fixtures/receipts.json`, `contracts/test/BatchRegistry.t.sol`, `backend/src/lib.rs`, `backend/src/modules/proofs/mod.rs`, `backend/tests/proofs.rs`

- [x] **H03 · Freeze daily batches**
  - Prerequisites · H02
  - Acceptance · One verified record maps to one frozen batch. Generate fresh salts and owner references. Skip empty days. Retain opaque references for open credits and warn before unbatched evidence expires.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test proofs`
  - Files · `backend/migrations/0411_batches.sql`, `backend/src/modules/proofs/mod.rs`, `backend/src/modules/proofs/batch.rs`, `backend/tests/proofs.rs`

- [x] **H04 · Validate chain identity and finality**
  - Prerequisites · H01, P06
  - Acceptance · Refuse mainnet, unexpected bytecode and chain IDs. Track the finality method. Exercise pending receipt, replaced block, finalized block and provisional 12-block confirmation.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test chain`
  - Files · `backend/src/platform/mod.rs`, `backend/src/platform/chain.rs`, `backend/tests/chain.rs`, `contracts/script/Deploy.s.sol`

- [x] **H05 · Anchor and recover interrupted writes**
  - Prerequisites · H03, H04
  - Acceptance · After a lost response, look up the existing root before retry. Matching roots confirm once. Mismatch halts the batch. Simulated RPC loss allows new evidence to queue.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test proofs`
  - Files · `backend/src/modules/proofs/mod.rs`, `backend/src/modules/proofs/anchor.rs`, `backend/src/platform/chain.rs`, `backend/tests/proofs.rs`

- [x] **H06 · Expose public and owner-only reads**
  - Prerequisites · H05
  - Acceptance · Public batch responses contain only permitted chain metadata. Receipt endpoints enforce ownership, show delayed status and allow private export only while material is retained.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test proofs`
  - Files · `backend/src/modules/proofs/mod.rs`, `backend/src/modules/proofs/receipts.rs`, `backend/tests/proofs.rs`

- [x] **H07 · Verify the contributor receipt**
  - Prerequisites · H06, V05
  - Acceptance · History reconstructs a leaf against an independently read root and warns about sharing. The mobile verifier passes all shared vectors and detects a changed speed, owner, salt, network or sibling.
  - Verify · `npm --prefix mobile test -- --runInBand receipt`
  - Files · `mobile/src/app/history.tsx`, `mobile/src/features/proofs/Receipt.tsx`, `mobile/src/features/proofs/verify.ts`, `mobile/src/features/proofs/receipt.test.tsx`

## G01 Stage 5 Gap bounties

Apply the [bounties](../spec/SPEC-bounties.md) specification, including its success criteria and boundaries.

- [x] **G01 · Select and fund offers**
  - Prerequisites · C04
  - Acceptance · Rotate eligible carrier and cell pairs including an empty baseline. Exclude unsafe areas. Freeze terms and roster, block overlaps and refuse less than the required reserved bonus funds.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test bounties`
  - Files · `backend/migrations/0501_offers.sql`, `backend/src/lib.rs`, `backend/src/modules/bounties/mod.rs`, `backend/src/modules/bounties/offers.rs`, `backend/tests/bounties.rs`

- [x] **G02 · Match historical terms exactly once**
  - Prerequisites · G01
  - Acceptance · A qualifying late upload earns the original bonus. A capture exactly at close does not. Concurrent matches create one slot per owner and offer. Emit BonusEvaluated even for no match.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test bounties`
  - Files · `backend/src/modules/bounties/mod.rs`, `backend/src/modules/bounties/matches.rs`, `backend/tests/bounties.rs`

- [x] **G03 · Close and expose offers**
  - Prerequisites · G02
  - Acceptance · Public terms reveal no roster. Personal eligibility is owner-only. A safety closure protects prior captures. Release unused reservations only after 72 hours and all earlier decisions are consumed.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test bounties`
  - Files · `backend/src/modules/bounties/mod.rs`, `backend/src/modules/bounties/routes.rs`, `backend/src/modules/bounties/close.rs`, `backend/tests/bounties.rs`

## R01 Stage 5 Buyer reports

Apply the [reports](../spec/SPEC-reports.md) specification, including its success criteria and boundaries.

- [x] **R01 · Approve a release for sale**
  - Prerequisites · C04, B03
  - Acceptance · The operator checks the release digest before enabling eligible area-week combinations. Preview uses public evidence only. Empty, delayed or quarantined releases stay unavailable for sale.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test reports`
  - Files · `backend/src/lib.rs`, `backend/src/modules/reports/mod.rs`, `backend/src/modules/reports/preview.rs`, `backend/src/modules/buyer_access/catalog.rs`, `backend/tests/reports.rs`

- [x] **R02 · Compare common evidence**
  - Prerequisites · R01
  - Acceptance · Only overlapping visible slices contribute to carrier or peak comparisons. Display counts, units and limitations. The fixture with cells 1–2 and 2–3 compares only cell 2.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test reports`
  - Files · `backend/src/modules/reports/mod.rs`, `backend/src/modules/reports/comparison.rs`, `fixtures/report.json`, `backend/tests/reports.rs`

- [x] **R03 · Protect saved report runs**
  - Prerequisites · R02
  - Acceptance · A canonical request refers to one owner and frozen release. Grant scope, owner, release status and expiry are rechecked on every read. Foreign IDs and quarantined releases yield no content.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test reports`
  - Files · `backend/migrations/0511_reports.sql`, `backend/src/modules/reports/mod.rs`, `backend/src/modules/reports/runs.rs`, `backend/tests/reports.rs`

- [x] **R04 · Stream a reproducible CSV**
  - Prerequisites · R03
  - Acceptance · Identical inputs produce identical bytes, fixed columns and order, safe spreadsheet text and blank suppressed values. Reauthorize each download with private no-store headers.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test reports`
  - Files · `backend/src/modules/reports/mod.rs`, `backend/src/modules/reports/csv.rs`, `fixtures/report.csv`, `backend/tests/reports.rs`

- [x] **R05 · Connect the buyer journey**
  - Prerequisites · R04, B04
  - Acceptance · A buyer previews evidence, chooses an offer, simulates payment, views accessible comparison tables and exports the same values. Disabled checkout, expiry, retry and revoked access are visible.
  - Verify · `npm --prefix mobile test -- --runInBand reports`
  - Files · `mobile/src/app/reports.tsx`, `mobile/src/app/_layout.tsx`, `mobile/src/features/reports/Table.tsx`, `mobile/src/features/reports/reports.test.tsx`, `mobile/src/features/buyer-access/Checkout.tsx`

## A01 Stage 6 Public map

Apply the [public-map](../spec/SPEC-public-map.md) specification, including its success criteria and boundaries.

- [x] **A01 · Serve public map areas and cells**
  - Prerequisites · G03, C04
  - Acceptance · Anonymous requests validate one parent area, carrier, band, week, context and metric. Public ETags change by release and filter. No private IDs or raw readings appear.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test public_map`
  - Files · `backend/src/lib.rs`, `backend/src/modules/public_map/mod.rs`, `backend/src/modules/public_map/routes.rs`, `backend/tests/public_map.rs`

- [x] **A02 · Display a guest heat map**
  - Prerequisites · A01, P10
  - Acceptance · The default guest screen uses H3 polygons, patterns, explicit units and one labeled carrier. A gap, unknown data and outside-pilot space appear differently. Locate me alone requests location.
  - Verify · `npm --prefix mobile test -- --runInBand overlay`
  - Files · `mobile/src/app/index.tsx`, `mobile/src/features/public-map/Overlay.tsx`, `mobile/src/features/public-map/Legend.tsx`, `mobile/src/features/public-map/overlay.test.tsx`, `mobile/src/api.ts`

- [x] **A03 · Add search, comparison and accessible detail**
  - Prerequisites · A02
  - Acceptance · Local search and the area list work without permission. Selection and carrier comparison match the chosen week, band, context, signal type and legend. No suppressed count appears.
  - Verify · `npm --prefix mobile test -- --runInBand filters`
  - Files · `mobile/src/app/index.tsx`, `mobile/src/features/public-map/Filters.tsx`, `mobile/src/features/public-map/AreaList.tsx`, `mobile/src/features/public-map/Detail.tsx`, `mobile/src/features/public-map/filters.test.tsx`

- [x] **A04 · Handle slow and offline results**
  - Prerequisites · A03
  - Acceptance · A delayed response cannot replace newer filters. Cache at most two public releases. Show age and retry or an accessible list if tiles fail. Hide stale offers while offline.
  - Verify · `npm --prefix mobile test -- --runInBand cache`
  - Files · `mobile/src/features/public-map/cache.ts`, `mobile/src/features/public-map/cache.test.ts`, `mobile/src/app/index.tsx`, `mobile/src/features/public-map/Overlay.tsx`

- [x] **A05 · Display gap opportunities**
  - Prerequisites · A04
  - Acceptance · Offer markers explain test SGP, carrier, time and roster conditions without implying service failure. Only personal eligibility or contributing prompts login.
  - Verify · `npm --prefix mobile test -- --runInBand offers`
  - Files · `mobile/src/features/public-map/Offers.tsx`, `mobile/src/features/public-map/offers.test.tsx`, `mobile/src/app/index.tsx`

- [ ] **A06 · Measure overlay performance and accessibility**
  - Prerequisites · A05
  - Acceptance · At least 30 warm-basemap trials at 10 Mbps and 100 ms latency meet the three-second p95 target. Screen-reader navigation works on both Android models with color-independent status labels.
  - Verify · Run `maestro test e2e/map.yaml` on both devices. Record timings, p95, screen-reader results and offline behavior. (Pending: two Android devices and a reachable HTTPS API. The native render benchmark is in `e2e/map_benchmark.py`.)
  - Files · `e2e/map.yaml`, `e2e/map_benchmark.py`, `mobile/src/app/index.tsx`, `docs/device-matrix.md`, `docs/map-performance.md`

## L01 Stage 6 Rewards

Apply the [rewards](../spec/SPEC-rewards.md) specification, including its success criteria and boundaries.

- [x] **L01 · Create a balanced test ledger**
  - Prerequisites · V03, G03, B03
  - Acceptance · Append-only postings conserve micro-SGP, reject overflow, prevent duplicate sources and record linked corrections. Unfunded obligations remain visible and negative spendable balances are impossible.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test rewards`
  - Files · `backend/migrations/0611_ledger.sql`, `backend/src/lib.rs`, `backend/src/modules/rewards/mod.rs`, `backend/src/modules/rewards/ledger.rs`, `backend/tests/rewards.rs`

- [x] **L02 · Apply base and bonus decisions**
  - Prerequisites · L01
  - Acceptance · Events can arrive in either order. Wait for the bonus disposition. Enforce one routine slot per cell, carrier and band with four per day. A qualifying bonus remains payable beyond the routine cap.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test rewards`
  - Files · `backend/src/modules/rewards/mod.rs`, `backend/src/modules/rewards/awards.rs`, `backend/src/modules/rewards/ledger.rs`, `backend/tests/rewards.rs`

- [x] **L03 · Freeze simulated revenue shares**
  - Prerequisites · L02
  - Acceptance · One event selects distinct contributors and one evidence handle each for the reference week. Reproduce the 20 and 80 SGP pools, deterministic three-way remainder, no-member balance and replay invariance.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test rewards`
  - Files · `backend/migrations/0613_revenue.sql`, `backend/src/modules/rewards/awards.rs`, `backend/src/modules/rewards/mod.rs`, `backend/src/modules/rewards/revenue.rs`, `backend/tests/rewards.rs`

- [x] **L04 · Manage holds and credit expiry**
  - Prerequisites · L03
  - Acceptance · Concurrent reservations have one winner. Repeated confirmation changes balances once. A live hold never expires. Unlinked credits show the 30-day deadline. Preserve opaque evidence through expiry.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test rewards`
  - Files · `backend/src/modules/rewards/mod.rs`, `backend/src/modules/rewards/holds.rs`, `backend/src/modules/rewards/expiry.rs`, `backend/tests/rewards.rs`

- [x] **L05 · Expose private earnings and public totals**
  - Prerequisites · L04
  - Acceptance · The owner sees credits by reason and status. Public period totals reconcile without owner identities, wallet-to-area links or individual orders. Support explicit no-wallet and funding delays.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test rewards`
  - Files · `backend/src/modules/rewards/mod.rs`, `backend/src/modules/rewards/routes.rs`, `backend/tests/rewards.rs`

- [x] **L06 · Show test-only balances**
  - Prerequisites · L05, I10, H07
  - Acceptance · Earnings and History display exact micro-unit values, base, bonus, shares, exclusions and open or reserved amounts. Nothing pending is labeled paid. Missing links lead to wallet settings.
  - Verify · `npm --prefix mobile test -- --runInBand balance`
  - Files · `mobile/src/app/earnings.tsx`, `mobile/src/app/history.tsx`, `mobile/src/app/_layout.tsx`, `mobile/src/features/rewards/Balance.tsx`, `mobile/src/features/rewards/balance.test.tsx`

## J01 Stage 6 Integrated journeys

- [ ] **J01 · Verify E1 and E2 on the real data path**
  - Prerequisites · A05, M12, V05, I10
  - Acceptance · A fresh install denies permissions and browses anonymously, opts in, pauses and clears queued data. Two independent offline observations verify once after replay while the map hides both.
  - Verify · Run `cargo test --manifest-path backend/Cargo.toml --locked --test journeys`, `maestro test e2e/guest.yaml` and `maestro test e2e/offline.yaml` on a seeded test environment.
  - Files · `e2e/guest.yaml`, `e2e/offline.yaml`, `backend/tests/journeys.rs`, `backend/tests/support/pilot.rs`

- [ ] **J02 · Verify E3 across all public filters**
  - Prerequisites · J01
  - Acceptance · Five independent qualifying failures publish a dead zone with no speed. A blank neighbor stays unknown. No filter combination reveals groups under five or their counts.
  - Verify · Run `cargo test --manifest-path backend/Cargo.toml --locked --test journeys` and `maestro test e2e/coverage.yaml`.
  - Files · `e2e/coverage.yaml`, `backend/tests/journeys.rs`, `fixtures/pilot.json`

- [ ] **J03 · Verify E5 and pre-payment accounting**
  - Prerequisites · J02, L06, R05
  - Acceptance · One PHP 500 order unlocks the correct report. Map, CSV and detail agree. A different area fails. Retrying all messages still leaves 15 base-plus-bonus SGP and 20 share SGP outstanding, none paid.
  - Verify · Run `cargo test --manifest-path backend/Cargo.toml --locked --test journeys` and `maestro test e2e/reports.yaml`. Reconcile five equal balances.
  - Files · `backend/tests/journeys.rs`, `backend/tests/support/pilot.rs`, `e2e/reports.yaml`, `docs/local-evidence.md`

## S01 Stage 7 Settlement

Apply the [settlement](../spec/SPEC-settlement.md) specification, including its success criteria and boundaries.

- [x] **S01 · Mint a fixed test supply**
  - Prerequisites · H06, L05, I05
  - Acceptance · One deployment sends 1,000,000 test SGP at six decimals to the treasury. No further minting or upgrade path exists. Assert supply and transfer events.
  - Verify · `forge test --root contracts --match-contract TokenTest -vvv`
  - Files · `contracts/src/SagappsToken.sol`, `contracts/test/Token.t.sol`

- [x] **S02 · Open funded distribution epochs**
  - Prerequisites · S01
  - Acceptance · Only the publisher opens unique nonempty epochs with adequate unreserved funds. Guardian pause and administrator resume emit events. Reads remain available.
  - Verify · `forge test --root contracts --match-contract DistributorTest -vvv`
  - Files · `contracts/src/Distributor.sol`, `contracts/test/Distributor.t.sol`

- [x] **S03 · Relay exactly one committed payment**
  - Prerequisites · S02
  - Acceptance · Verify the chain-bound proof, recipient, positive amount and unused global payout ID. A second relay, modified proof or failed transfer leaves state and balances correct.
  - Verify · `forge test --root contracts --match-contract DistributorTest -vvv`
  - Files · `contracts/src/Distributor.sol`, `contracts/test/Distributor.t.sol`, `fixtures/payouts.json`

- [x] **S04 · Prove payout invariants**
  - Prerequisites · S03
  - Acceptance · Fuzz epoch opening, payment, pause and replay. Confirm reserved units are backed and confirmed plus remaining equals each epoch total. Exercise wrong chain and contract vectors.
  - Verify · `forge test --root contracts --match-contract SettlementInvariantTest -vvv`
  - Files · `contracts/test/SettlementInvariant.t.sol`, `contracts/test/Distributor.t.sol`

- [x] **S05 · Deploy the full suite locally**
  - Prerequisites · S04
  - Acceptance · The deploy script sets separate test roles, funds the distributor and writes an ignored manifest. Verify bytecode hashes, token decimals, chain and roles before writes.
  - Verify · Run `forge test --root contracts --match-contract DeploymentTest -vvv`, the local deployment command from the spec and `cargo test --manifest-path backend/Cargo.toml --locked --test chain`.
  - Files · `contracts/foundry.toml`, `contracts/script/Deploy.s.sol`, `contracts/test/Deployment.t.sol`, `backend/src/platform/chain.rs`, `backend/src/main.rs`, `backend/tests/chain.rs`, `backend/tests/proofs.rs`, `docs/development.md`

- [ ] **S06 · Reserve eligible credits**
  - Prerequisites · S05
  - Acceptance · Select only current linked wallets with confirmed roots and adequate funds. One atomic hold covers exact credits. Missing anchors, depleted funding and stale wallets yield visible reasons.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test settlement`
  - Files · `backend/migrations/0701_settlement.sql`, `backend/src/lib.rs`, `backend/src/modules/settlement/mod.rs`, `backend/src/modules/settlement/reserve.rs`, `backend/tests/settlement.rs`

- [ ] **S07 · Freeze an epoch manifest**
  - Prerequisites · S06
  - Acceptance · Verify all supporting roots, compute policy and evidence digests, match Solidity payout vectors and sum exact leaf amounts. A changed wallet before broadcast invalidates the private epoch safely.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test settlement`
  - Files · `backend/src/modules/settlement/mod.rs`, `backend/src/modules/settlement/epoch.rs`, `fixtures/payouts.json`, `backend/tests/settlement.rs`

- [ ] **S08 · Persist and submit transaction intents**
  - Prerequisites · S07
  - Acceptance · Save the signed transaction hash and nonce before sending. Serialize signer nonces. Confirm an epoch before relaying. Restart after a lost response queries state before another attempt.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test settlement`
  - Files · `backend/migrations/0702_attempts.sql`, `backend/src/modules/settlement/mod.rs`, `backend/src/modules/settlement/submit.rs`, `backend/src/platform/chain.rs`, `backend/tests/settlement.rs`

- [ ] **S09 · Reconcile payment events**
  - Prerequisites · S08
  - Acceptance · Only canonical matching Paid and Transfer evidence permits a single ledger confirmation. A pre-confirmation reorg returns to pending. A later mismatch pauses new payouts without freeing ambiguous holds.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test settlement`
  - Files · `backend/src/modules/settlement/mod.rs`, `backend/src/modules/settlement/reconcile.rs`, `backend/src/platform/chain.rs`, `backend/tests/settlement.rs`

- [ ] **S10 · Expose reconciliation and payment status**
  - Prerequisites · S09, L06
  - Acceptance · Bounded operator replay cannot double credit. Public epoch manifests contain no individual evidence links. Owners see masked destination, testnet reference, state and retry reason in Earnings.
  - Verify · Run `cargo test --manifest-path backend/Cargo.toml --locked --test settlement` and `npm --prefix mobile test -- --runInBand payout`.
  - Files · `backend/src/modules/settlement/mod.rs`, `backend/src/modules/settlement/routes.rs`, `backend/tests/settlement.rs`, `mobile/src/app/earnings.tsx`, `mobile/src/features/settlement/payout.test.tsx`

- [ ] **S11 · Verify E4 and local E6**
  - Prerequisites · S10, J03, S04
  - Acceptance · With the RPC unavailable, collection, map and reports continue. Restore it, check the late bonus and tampered receipt, and reconcile five gains of 7,000,000 units each. Replay sync, checkout, broadcast and reconciliation with no balance change.
  - Verify · Run `cargo test --manifest-path backend/Cargo.toml --locked --test settlement_e2e` against Anvil and `maestro test e2e/earnings.yaml`. Compare event logs to wallet deltas.
  - Files · `backend/tests/settlement_e2e.rs`, `backend/tests/support/pilot.rs`, `e2e/earnings.yaml`, `docs/local-evidence.md`

## D01 Stage 7 Erasure and operations

- [ ] **D01 · Erase private measurement and review data**
  - Prerequisites · V05, I06, M12
  - Acceptance · An account erasure reaches each owner through the lifecycle dispatcher. Delete readings, probes, review matches, derived indexes and private event payloads within 24 hours. Enforce the 30-day evidence limit daily.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test erasure`
  - Files · `backend/src/lib.rs`, `backend/src/modules/measurements/ingest.rs`, `backend/src/modules/verification/facts.rs`, `backend/src/platform/outbox.rs`, `backend/tests/erasure.rs`

- [ ] **D02 · Remove access and unpublished associations**
  - Prerequisites · D01, R05, G03
  - Acceptance · Delete grants, buyer references, report runs, roster links and private coverage indexes. Preserve published digests and only necessary non-identifying totals. No later build includes deleted evidence.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test erasure`
  - Files · `backend/src/modules/buyer_access/access.rs`, `backend/src/modules/reports/runs.rs`, `backend/src/modules/bounties/matches.rs`, `backend/src/modules/coverage/release.rs`, `backend/tests/erasure.rs`

- [ ] **D03 · Reconcile erasure with payment state**
  - Prerequisites · D02, S10
  - Acceptance · Erase wallet and receipt associations, reverse unreserved test credits and preserve opaque in-flight references. An actionable payment cannot be redirected or released. Keep confirmed roots unchanged.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test erasure`
  - Files · `backend/src/modules/identity/erasure.rs`, `backend/src/modules/proofs/receipts.rs`, `backend/src/modules/rewards/expiry.rs`, `backend/src/modules/settlement/reconcile.rs`, `backend/tests/erasure.rs`

- [ ] **D04 · Exercise E7 through restore**
  - Prerequisites · D03, S11
  - Acceptance · Delete a contributor with a pending payout. Restore an encrypted disposable backup, replay tombstones before reads and confirm no account, queue, receipt or location association reappears. Public digests and roots remain stable.
  - Verify · Run `cargo test --manifest-path backend/Cargo.toml --locked --test erasure` and `maestro test e2e/erasure.yaml`. Verify 30-day backup rotation in the documented isolated restore drill.
  - Files · `backend/tests/erasure.rs`, `backend/tests/support/restore.rs`, `e2e/erasure.yaml`, `docs/restore.md`, `docs/local-evidence.md`

- [ ] **D05 · Exercise operational alarms**
  - Prerequisites · D03, S11
  - Acceptance · Queue age, expired leases, delayed releases, suppression, probe health, chain failures and imbalances produce redacted metrics and actionable recovery steps. A forced imbalance stops payouts only.
  - Verify · `cargo test --manifest-path backend/Cargo.toml --locked --test operations`
  - Files · `backend/src/platform/telemetry.rs`, `backend/src/main.rs`, `backend/tests/operations.rs`, `docs/operations.md`, `docs/threat-model.md`

## Q01 Pilot review and release evidence

- [ ] **Q01 · Reproduce a clean local run**
  - Prerequisites · D04, D05, A06, S11
  - Acceptance · A fresh checkout can bootstrap locked dependencies, migrate an empty database and repeat all local E1–E7 scenarios. Record layer-specific coverage, at least eight distinct contract cases and all required negative paths.
  - Verify · Execute the shared build, lint, coverage and test commands plus the device journeys. Run `cargo llvm-cov --manifest-path backend/Cargo.toml --locked --all-targets --summary-only` for Rust and inspect domain-level reports. Confirm at least 80% authored Rust and mobile domain line coverage separately. Record the exact coverage commands and revision.
  - Files · `README.md`, `docs/development.md`, `docs/local-evidence.md`, `docs/coverage.md`

- [ ] **Q02 · Review field configuration**
  - Prerequisites · Q01
  - Acceptance · Document selected cells, carrier aliases, enrollment, reviewers, budget, mail and probe services. Separate synthetic and device evidence. Record unresolved decisions, data consumed, time to corroboration and disclosure limitations without inventing field results.
  - Verify · Compare both device records and the configuration against the approved pilot rules. Keep the field check open if inputs or actual observations are missing.
  - Files · `docs/pilot-readiness.md`, `docs/device-matrix.md`, `docs/operations.md`

- [ ] **Q03 · Confirm peaqEVM prerequisites**
  - Prerequisites · Q01
  - Acceptance · Document independently confirmed test chain, RPC, explorer, test funding, signer roles, bytecode compatibility and finality behavior. Leave unresolved values pending. No public writes in this task.
  - Verify · Check read-only network identity and supported RPC methods against current provider documentation and the local manifest. Reject mainnet or any mismatch.
  - Files · `docs/testnet-readiness.md`, `docs/operations.md`

- [ ] **Q04 · Complete public E6 only with authorization**
  - Prerequisites · Q03
  - Acceptance · After explicit public deployment approval, demonstrate a test-only anchor and transfer with recovery from interrupted RPC access. Record chain ID, deployment addresses, explorer URLs, transaction hashes, revision and reconciled totals without secrets.
  - Verify · Verify contract identities and events independently on the approved explorer. Compare final wallet changes, roots and ledger to local expectations. Keep this item open without approval and testnet evidence.
  - Files · `docs/testnet-evidence.md`, `README.md`

- [ ] **Q05 · Present the pilot review**
  - Prerequisites · Q02, Q04
  - Acceptance · The review distinguishes local, physical-device and authorized testnet evidence, links every E1–E7 result, includes unresolved field limitations and makes no claim of population-wide coverage or real payment readiness.
  - Verify · Walk through guest, contributor, buyer and operator journeys using only synthetic demonstration data and check every evidence link and absence of secrets.
  - Files · `docs/pilot-readiness.md`, `docs/demo.md`, `README.md`
