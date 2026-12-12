# Sagapps · SGP earnings and revenue sharing — V1

**Approved** · [`rewards`](capability-map.md) · Depends on [`verification`](SPEC-verification.md), [`bounties`](SPEC-bounties.md), [`buyer-access`](SPEC-buyer-access.md)

## Objective

Show each contributor how a verified reading becomes test SGP and make every credit reproducible. Account for obligations separately from blockchain transfers.

## Pilot rules

| Source | Calculation | Unique earning key |
| --- | --- | --- |
| Base | 1 test SGP for a verified observation. Admit the first four routine observations processed per account and Manila capture day, at most one per cell, carrier and band per day. | Reading ID and base kind |
| Gap bonus | Add 2 test SGP for the default matched offer. Use its frozen amount. A matched reading always receives one base even beyond routine limits. It consumes no routine slot. | Offer ID and account |
| Simulated revenue | Share 20% of a configured demo allocation of 100 test SGP per area-week order or 400 per pass. The remaining 80% stays in the demo treasury. | Revenue event ID and account |

These demo allocations are fixed independently of PHP prices. No PHP redemption or exchange rate exists. The app displays the base, bonus, revenue share, excluded reason, associated period and test-only balance. A verified reading beyond a routine cap still contributes to coverage and may qualify for revenue sharing.

### Verification and funding

Wait for both the verified fact and `bonusDisposition`. Lock the account/day counters and record processing sequence so concurrent retries do not change the result. Each award references its eligible verified reading and policy version. Copy the opaque evidence handle from the verified fact when creating the award. Drop the reading ID and any cell-specific attribution when its evidence expires. Missing wallet or pending anchor changes payout readiness only. Pending, rejected, expired or deleted evidence never creates a new credit. Pay for usefulness independent of signal quality or measured speed.

For each confirmed simulated order, select distinct active contributors with at least one verified fact in the reference area and week at the revenue event. Freeze the eligible IDs and one supporting reading per contributor, choosing earliest capture then smallest ID. A 100-sample contributor receives the same share as a one-sample contributor. Omit ineligible accounts before freezing. Process the two-week sales window before source evidence expires. Never rebuild an existing split from a later membership list.

Compute `pool = floor(allocation_units × 20 / 100)`. For N eligible contributors grant `floor(pool / N)` each. Distribute one remaining micro-unit apiece in ascending order of the hash of event ID and private account ID until exhausted. For example, with three recipients the first two receive the two extra units from a 20 SGP pool. If N is zero, record the entire pool as unallocated. Each pool must reconcile to allocated plus unallocated, even after a replay. Publish the period's simulated order totals, allocation, split percentage, distributed and unallocated amounts across the whole pilot. Keep account membership and area-to-wallet links private.

**Example.** A simulated PHP 500 report allocates 100 test SGP. Three contributors share 20,000,000 micro-SGP as 6,666,667, 6,666,667 and 6,666,666. A member receiving the first share plus one matched reading sees 9.666667 test SGP. Receiving a later transfer moves that amount out of outstanding earnings exactly once.

## Data and interfaces

Own `earning_decisions`, `daily_limits`, `revenue_pools`, `ledger_entries` and `payout_holds`. Use balanced, append-only postings with one source key per decision. Transfer from the appropriate budget into contributor payable, move payable to reserved on payout, then reserved to paid on confirmation. An unfunded obligation is visibly awaiting funding. Block new offers or sales before exceeding configured demo allocations. No negative spendable balances. Corrections use a linked compensating entry and reason.

`GET /me/earnings` returns open, reserved and paid amounts by kind, decision reasons and paged entries. `GET /rewards/periods/{week}` returns only pilot-level policy and reconciliation totals. Provide `openCredits(account)`, `reserve(creditIds, payoutId)`, `confirm(payoutId, transferRef)` and `release(payoutId, reason)`. Only settlement may call these internal mutations. Emit `CreditPosted` on commit. An existing reservation cannot be reused by another payout.

Require wallet linking within 30 days of credit, display the deadline and warn before expiry. Retain opaque credit-to-batch references independently of the 30-day measurement payload so delayed confirmation can proceed. A credit in a live payout cannot expire or be reused. Account deletion forfeits unreserved test balances with a recorded reversal. Retain only non-identifying ledger references after erasure.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/rewards/` is `cargo test --manifest-path backend/Cargo.toml --test rewards`.

Use property tests for conservation, checked integer limits and deterministic remainder allocation. Randomize message order and replay each event in SQLx tests.

## Success criteria

- E4 produces one base and one bonus for an eligible capture. A fifth routine observation on the same day returns a cap reason. A qualifying offer beyond that cap still earns its stated total.
- E5 reproduces the three-way split above. A duplicate revenue event or repeated verified fact cannot create another credit. A zero-member pool remains entirely unallocated.
- Two parallel reservations on the same credit allow one winner. A repeated transfer confirmation leaves paid and reserved totals unchanged.
- Across all fixtures, credited units equal open plus reserved plus paid plus reversed units. The app shows pending proof, missing wallet or funding delay without asserting payment.

## Boundaries

Always use integer units, immutable source terms and a reconciled ledger. Ask first before changing issuance, eligibility or revenue percentages. Never promise token value, pay based on reported speed or count a pending transaction as paid.

## Out of scope (deferred)

Market valuation, staking, referral payouts, live sales revenue and fiat conversion require separate economics and review.

## Open questions

Are the proposed caps, equal contributor split and 30-day wallet window acceptable for the field pilot?
