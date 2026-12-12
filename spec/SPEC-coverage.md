# Sagapps · Area evidence and privacy thresholds — V1

**Approved** · [`coverage`](capability-map.md) · Depends on [`verification`](SPEC-verification.md)

## Objective

Turn verified evidence into comparable, reproducible map and report figures while protecting people in sparsely measured areas.

## Publication contract

A week runs from Monday 00:00 through the next Monday 00:00 exclusive in Asia/Manila. Use four capture bands, 00–06, 06–12, 12–18 and 18–24. Freeze the prior week on Thursday at 01:00 after the 72-hour decision horizon. Wait for all due decisions to finish, mark late releases delayed and never publish partial snapshots as complete.

The atomic slice is week × cell × carrier × band × context. Only verified fields count. For each contributor and slice, use the earliest verified outcome per modality, breaking equal timestamps by reading ID. For service availability use the earliest verified active or no-service outcome together as one choice. Signal-only readings do not establish data availability. This prevents one frequent phone from dominating a slice. Active speed and latency have their own one-per-person choice even if an earlier failure represented that person in the service metric.

| Metric | Calculation and release rule |
| --- | --- |
| Service failure | No-service observations divided by eligible service observations. Require five distinct contributors in the denominator. Label 80% or more an observed dead zone, 20% to below 80% intermittent, otherwise mostly available. |
| Download, upload, latency | Median of one successful active test per contributor, each metric requiring five independent values. Show Mbps to one decimal and ms to nearest integer. |
| Signal | Median dBm grouped by signal type, with five contributors for each displayed metric. Never mix LTE RSRP and NR SS-RSRP. |
| Confidence | Per metric show eligible sample count, period and a limited-evidence label for 5–9 contributors. Below five return only insufficient data, with null count, value and status. |

Medians use the mean of the middle two values for even counts. Classify before rounding. An entirely missing cell and a suppressed slice have identical public representations. No precise markers, raw rows, last-person timestamps or suppressed totals. These minimums reduce exposure but cannot guarantee anonymity.

Allow filtering only across a fixed set of released slices. Broader views may combine already visible figures only. For speed and signal show the median of visible slice medians, explicitly labeled. For service use the ratio of summed published failures to summed denominators. Label counts as observations across slices, never unique people across the roll-up. Do not expose a second overlapping raw total or an arbitrary polygon query. Keep a single immutable release per period. Quarantine a disputed release instead of exposing before/after subtraction.

## Data and interfaces

Own `coverage_releases`, `slice_metrics` and private `sampling_gaps`. Store release ID, version, cutoff, method, digest of sorted public rows and generation time. An identical rebuild produces the same content digest. Public aggregates can outlive private evidence. Late erasure removes private inputs from future builds.

Provide `releasedCells(area, week, filters)`, `releaseManifest(week)` and `areaSummary(area, week)` to the map and reports. Provide `gapClass(cell, carrier)` internally to bounties using the prior closed week. Treat cells with no input and those with fewer than five distinct contributors across that cell and carrier as one under-sampled class. Never export the internal count. A lack of observations indicates a sampling opportunity only.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/coverage/` is `cargo test --manifest-path backend/Cargo.toml --test coverage`.

Use reference SQL fixtures plus randomized permutations and tests for privacy across every supported filter combination.

## Success criteria

- E2 withholds values and counts. In E3, five failures out of five show a dead zone with no fabricated speed, while four out of five meet the same 80% threshold.
- Four successes and one failure publish 20% intermittent service but no speed median. Five successful values of 2, 4, 5, 9 and 80 Mbps show 5.0 Mbps.
- Repeating a contributor's test 100 times cannot reach the threshold. A hidden indoor group cannot be recovered by subtracting the outdoor group from a combined total.
- Weekly boundaries use Manila time, including Sunday 16:00 UTC. Running the same frozen input twice yields one digest regardless of event order.

## Boundaries

Always render insufficient data explicitly and retain the metric denominator. Ask first before reducing minimum group size or adding intersecting filters. Never infer service quality from a blank cell.

## Out of scope (deferred)

Population weighting, differential privacy, official boundary overlays and independent certification require further statistical review.

## Open questions

Does the proposed cell size and five-contributor minimum provide useful rural coverage with acceptable disclosure risk?
