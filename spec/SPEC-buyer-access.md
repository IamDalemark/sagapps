# Sagapps · Buyer entitlements and simulated revenue — V1

**Approved** · [`buyer-access`](capability-map.md) · Depends on [`identity`](SPEC-identity.md)

## Objective

Let a telco, LGU or business try both purchasing models with an auditable, strictly simulated balance. Separate access decisions from report generation.

## Products and behavior

The buyer selects an allowlisted resolution 7 area and a closed Manila week, previews available evidence through Reports and sees a simulation notice. No payment details are requested. Simulated orders use server catalog prices and a unique checkout reference. The app disables purchase when the preview shows insufficient data. At both quoting and confirmation the server requires an enabled area and week in the operator-maintained release catalog. A disabled or unlisted combination grants nothing even if the app submits it directly.

| SKU | Example price | Entitlement |
| --- | --- | --- |
| `area-week` | PHP 500 | One selected published week for one area, accessible for 30 days after confirmation |
| `area-pass` | PHP 2,000 | All released weeks for one area for 30 days after confirmation. No automatic renewal. |

For both products, attribute the simulated revenue share to a single reference week in that area. For a pass this is the most recent released week at checkout. Display this simplified allocation before confirmation. The shared pilot calendar admits purchases for the two latest closed and released weeks. The calendar and area allowlist are configuration. The Reports module enforces actual release availability. If a snapshot is delayed, pause catalog sales for that release.

## Data and interfaces

Own `orders`, `entitlements` and `revenue_events`. `POST /orders` requires a buyer, SKU, area and eligible reference week. Return a server quote valid for ten minutes. `POST /orders/{id}/simulate` accepts success or failure for the owner in pilot mode only. Lock the pending order and allow exactly one terminal result. Expired or failed orders grant nothing. A confirmed order, dated entitlement and immutable `RevenueRecorded` event commit together. Deny overlapping duplicate active purchases of the same product and scope.

`GET /me/orders` returns status, expiry and terms. Provide `canRead(buyer, area, week, now)` and `revenue(eventId)` internally. Never authorize by order ID alone. A grant expires at its exclusive upper bound. Operator revocation removes future access and records a reason. Previously exported files cannot be recalled. Simulated settled revenue remains in the historic ledger.

`RevenueRecorded` contains event and order IDs, area, reference week, SKU, centavos, policy version and UTC confirmation time. Omit buyer identity from downstream reward facts. An area with no eligible evidence produces zero distributions and a recorded unallocated balance.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/buyer_access/` is `cargo test --manifest-path backend/Cargo.toml --test buyer_access`.

Use SQLx concurrency tests, a frozen calendar and UI tests for simulated checkout.

## Success criteria

- A failed purchase, expired quote, altered amount, non-buyer request or foreign order yields no entitlement or revenue.
- Two concurrent successful confirmations yield one order result, one grant and one revenue event.
- A one-off grant fails for an adjacent week. A pass succeeds for a second released week in that area and fails exactly at expiry, after revocation or in another area.
- E5 produces one simulated pool despite repeated confirmation.

## Boundaries

Always derive prices and dates on the server. Ask first before changing pricing or attribution. Never collect billing credentials or present simulation as a real payment.

## Out of scope (deferred)

Payment gateways, refunds, invoices, taxes and automatic renewals require a live commercial policy.

## Open questions

Should pass revenue later be split by weeks viewed or by the full subscription period?
