# Sagapps · Coverage-gap offers — V1

**Approved** · [`bounties`](capability-map.md) · Depends on [`coverage`](SPEC-coverage.md), [`verification`](SPEC-verification.md)

## Objective

Direct contributors to places with little evidence without penalizing the first person for slow corroboration. Show what qualifies, what the extra reward is and when an offer closes.

## Offer policy

On release, evaluate each enabled cell and carrier against the previous week's private gap class. Include eligible cells with no evidence. Prioritize a rotating list of least recently featured cells, breaking ties by H3 index. Operators can exclude unsafe or inaccessible areas with a reason. Never prompt trespassing, driving while using the app or visiting a particular home. Users may contribute through normal travel.

Publish at most one offer per cell and carrier at a time. On the first launch use a designated empty baseline across configured cells. Default offer duration is seven days from publication with a bonus of 2 test SGP in addition to a 1 SGP eligible base reading. Store start inclusive, end exclusive, carrier, cell, policy, bonus and funding ceiling. Freeze terms on publication. Filling the gap early prevents renewal but does not invalidate the offer.

For a bounded pilot, cap contributing accounts with active grants at 100 per offer cohort. Freeze the eligible roster at opening. Reserve 200 test SGP per offer for one bonus per roster member. Do not open an underfunded offer. Later joiners can earn base rewards and qualify for the next offer. The map must disclose this condition before a test. No public list of eligible users.

## Eligibility and interfaces

- `GET /bounties?area=…` returns active offers, their cell, carrier, amount, times and terms. `GET /me/bounties/{id}` gives personal eligibility, never roster membership of others. Use `POST /admin/bounties` to publish a validated, reserved offer. Closing for safety stops future eligibility at an audited effective time and preserves prior captures.
- Evaluate each `ReadingVerified` against the historical terms at **capture** time, even after offline sync. Require roster membership, matching cell and carrier and an eligible modality. Capture must lie within the accepted upload and decision windows. No retroactive offer selection based on current conditions.
- In one locked transaction, reserve the first qualifying verified reading processed per account and offer, keyed by `(offer_id, account_id)`. Return the existing match on replay. Later matches keep normal base eligibility only. A matched reading qualifies for a base credit even if the routine base cap has already been reached. Charge that extra base to the separate pilot base budget.
- Keep unused bonus reservations through the last possible decision and worker backlog. Release only after the effective close plus 72 hours and all prior verifications have been consumed. Forfeit deleted accounts' unpaid test bonuses and block duplicate claims against their reserved slots.

Own `offers`, `offer_rosters`, `bonus_reservations` and `offer_matches`. Provide `bonusDisposition(readingId)` returning pending, none or matched with immutable amount, policy and offer ID. Emit `BonusEvaluated` for every verified reading, including a zero outcome. Rewards must await this disposition to avoid an order-dependent missing bonus.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/bounties/` is `cargo test --manifest-path backend/Cargo.toml --test bounties`.

Exercise offer intervals, concurrent verifications, historical terms, roster boundaries and depleted budgets using a fixed clock.

## Success criteria

- Under-sampled and empty cells can qualify. A well-sampled cell never gets a new gap offer solely for having slow speeds.
- A roster member's capture one second before close can earn 3 SGP after confirmation the next day. A capture exactly at close earns no bonus. E4 passes.
- Two simultaneous matches from one owner yield one 2 SGP bonus. One hundred distinct eligible owners cannot spend more than 200 bonus SGP.
- A roster miss displays base-only eligibility and an underfunded offer never appears active.

## Boundaries

Always display terms and use server-side eligibility. Ask first before changing a published budget or adding targeted incentives. Never disclose exact participant counts or make a speed result itself more profitable.

## Out of scope (deferred)

Open-ended campaigns, sponsor bidding and live token deposits need funding and abuse controls beyond a bounded pilot.

## Open questions

Is a fixed pilot roster acceptable, or should the next version support funded slots for contributors who join mid-offer?
