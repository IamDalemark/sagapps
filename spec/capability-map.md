# Sagapps capability map — V1

**Module boundaries and build order approved.** Help people in the Philippines compare actual mobile service and earn SGP for filling gaps in the map. Give buyers evidence about areas while keeping individual readings private.

Read the [shared project specification](SPEC.md) first. The module links below define each capability. The shared specification and all 11 module specifications were approved on 13 December 2026.

One Git repository holds the Android-first React Native (Expo) app, a single Rust backend backed by PostgreSQL, and peaqEVM contracts. The rows below describe responsibilities within that project. All backend modules run in the same deployment.

| Module ID | Responsibility | Depends on |
| --- | --- | --- |
| [`identity`](SPEC-identity.md) | Manage contributor and buyer accounts, roles, collection consent and wallet links. | — |
| [`measurements`](SPEC-measurements.md) | Collect opt-in background and manual mobile tests with location, time, carrier, signal, latency, download, upload and optional indoor/outdoor labels. Queue offline observations for sync. | `identity` |
| [`verification`](SPEC-verification.md) | Cross-check independent nearby readings, flag suspicious submissions and keep uncorroborated observations pending. | `measurements` |
| [`coverage`](SPEC-coverage.md) | Produce privacy-protected area summaries by carrier, time and setting. Distinguish observed service failures from insufficient evidence. | `verification` |
| [`bounties`](SPEC-bounties.md) | Identify under-sampled areas, publish time-limited bonuses and match verified readings to eligible offers. | `coverage`, `verification` |
| [`public-map`](SPEC-public-map.md) | Show a free Mapbox heat map, dead zones, carrier comparisons, time-of-day filters and available bounties. | `coverage`, `bounties` |
| [`buyer-access`](SPEC-buyer-access.md) | Track subscriptions, one-off area purchases, access rights and attributable revenue. | `identity` |
| [`reports`](SPEC-reports.md) | Deliver authorized area reports with sample counts, comparisons and limitations. Buyers receive aggregates only. | `coverage`, `buyer-access` |
| [`proofs`](SPEC-proofs.md) | Anchor verified batches on peaqEVM and issue private inclusion receipts. Keep raw readings, precise locations and account identities off-chain. | `verification` |
| [`rewards`](SPEC-rewards.md) | Account for base SGP, gap bonuses and revenue shares. Show each contributor their earnings and prevent duplicate credits. | `verification`, `bounties`, `buyer-access` |
| [`settlement`](SPEC-settlement.md) | Pay SGP to linked wallets on peaqEVM, link payouts to proven batches and reconcile transaction status with earnings. | `identity`, `proofs`, `rewards` |

## Build order

Modules in the same row can proceed independently once their dependencies are ready.

| Stage | Modules |
| --- | --- |
| 1 | `identity` |
| 2 | `measurements`, `buyer-access` |
| 3 | `verification` |
| 4 | `coverage`, `proofs` |
| 5 | `bounties`, `reports` |
| 6 | `public-map`, `rewards` |
| 7 | `settlement` |

## Pilot scope

- **Sparse areas.** A first reading helps identify where corroboration is needed. It earns a bonus after independent verification, even if the offer has since closed, provided the reading was eligible when captured.
- **Privacy and trust.** A contributor can prove their reading was included without publishing a wallet-to-location history. A batch proof makes later alterations detectable. It cannot establish that a phone measured accurately or that every submission was included.
- **Pilot economics.** Exercise purchases and revenue sharing with simulated payments and test SGP. Defer live billing, mainnet transfers and local cash-out until the team selects payment providers and funding rules.
