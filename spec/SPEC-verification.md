# Sagapps · Independent corroboration and review — V1

**Approved** · [`verification`](capability-map.md) · Depends on [`measurements`](SPEC-measurements.md)

## Objective

Distinguish an isolated observation from a corroborated measurement while giving early contributors in sparse areas time to find a match.

## Decision policy

Own `decisions`, `peer_matches` and `review_actions`. Maintain one current decision per reading and an append-only history until the shared erasure deadline. Process accepted items in both directions so late evidence can release an earlier reading. Serialize decisions by cohort and deduplicate the processing event.

| State | Meaning and allowed next step |
| --- | --- |
| `pending` | Valid but lacks an independent match. Recheck on arrivals until 72 hours after capture. |
| `flagged` | Evidence has a suspicious pattern or inconsistent probe receipt. Quarantine for operator review by the same deadline. |
| `verified` | Passed all checks with at least one eligible independent peer. Terminal for this policy. |
| `rejected` | Contradictory or invalid evidence, or confirmed manipulation. Terminal with a reason code. |
| `expired` | Insufficient corroboration or unresolved flag at the deadline. No publication or payment. |

Validate time, signature status, supported carrier and SIM state, receipt bytes and endpoint health. An impossible shape is rejected. A reused installation across different accounts, overlapping tests or repeated identical probe traces merit review. An operator can reject or clear a flag to pending with a reason. They cannot waive corroboration. A slow but plausible result alone is never grounds for a flag.

Match distinct accounts **and** distinct registered installations, in the same resolution 8 cell, on the same carrier, context and Manila time band, within 24 hours of each other. Compare capture time, not arrival time. A pending pair may verify together. Exclude flagged, rejected and expired peers. Neither a signature nor distinct installs rule out coordinated fraud.

- Two qualifying no-service outcomes confirm a failure. A failed probe alone cannot join that cohort.
- Two successful, server-receipted cellular tests confirm connectivity. Preserve speed and latency variation. Cross-check the timing and bytes against each probe's own server receipt. Quarantine inconsistent evidence rather than discarding a genuine slow tail.
- Two signal-only readings need the same radio metric and values within 15 dB. Apply the same signal check separately to signal attached to an active test. Withhold unconfirmed signal without losing confirmed throughput.
- Require a matching modality. Contradictory outcomes can coexist in a cell. Without independent support each remains pending. Finalize the eligible field mask at verification. Never issue a second award for additional fields.

## Interfaces

Provide `GET /me/decisions?reading_id=…` with state, reason, eligible fields and deadline. Operators use `GET /admin/reviews` and `POST /admin/reviews/{id}/decision` with expected revision, reason and disposition. A reviewer cannot review their own submission. Hide peer identities, exact peer times and counts from contributors.

Emit `ReadingVerified` once per verified reading. Internal `verifiedFact(id)` exposes an opaque random evidence handle, private owner reference, reading ID, accepted digest, capture and decision times, area, cell, carrier, band, context, eligible measurements, consent and policy versions. Expose `verifiedForAreaWeek(area, week)` to authorized internal consumers only. For a material error discovered after finalization open an incident, halt affected publication and settlement and issue an explicit correction notice. Never mutate an anchored leaf or silently retract an on-chain transfer.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/verification/` is `cargo test --manifest-path backend/Cargo.toml --test verification`.

Use an injected clock, synthetic installation signatures and concurrent transaction tests with out-of-order and duplicate delivery.

## Success criteria

- Two pending observations from different accounts on one installation fail independence. One owner using two phones also fails.
- At a 15 dB difference matching signal-only readings pass. A 16 dB difference remains pending. A slow and a fast valid active test may both pass.
- A valid offline peer captured 23 hours later and uploaded 47 hours after that confirms the first observation before its deadline. Reversing arrival order yields the same pair.
- No peer after 72 hours results in expiry. An operator cannot force verification. Exactly one verified fact per ID reaches downstream modules in E2.

## Boundaries

Always record why a decision changed. Ask first before changing tolerance, deadlines or anti-abuse policy. Never equate a missing peer with fraud.

## Out of scope (deferred)

Hardware attestation, independent field auditors and automated fraud scoring need pilot evidence and bias evaluation.

## Open questions

How many rural observations remain unmatched under this policy, and can an operator review flags before expiry?
