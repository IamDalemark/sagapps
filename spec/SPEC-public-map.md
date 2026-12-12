# Sagapps · Free coverage map — V1

**Approved** · [`public-map`](capability-map.md) · Depends on [`coverage`](SPEC-coverage.md), [`bounties`](SPEC-bounties.md)

## Objective

Help a visitor compare the service people actually observed in a neighborhood. Give contributors a separate way to discover useful measurement opportunities.

## Interaction and accessibility

- Start at the configured pilot extent using a Mapbox basemap and a distinct area overlay. Search a local city or neighborhood index, pan or zoom without granting location. Request foreground location only on Locate me. Do not start collection from the map. Provide an accessible area list with the same values.
- Default to the latest released week, one labeled carrier, all contexts, all bands and service availability. Controls switch carrier, week, band, indoor/outdoor/unknown and metric. Offer side-by-side carriers for one selected cell. Reset filters explicitly. Preserve the legend, units, week and data freshness on every view.
- Paint H3 polygons without interpolation. Show observed dead zones with red hatching, intermittent service with amber stripes, mostly available with a solid teal fill and insufficient evidence in neutral gray with a question mark. Distinguish outside-pilot space with no overlay. For continuous metrics show a labeled scale in Mbps, ms or dBm with a separate legend per signal type. Never average incompatible signals.
- Tapping a cell opens its place label, period, carrier, coverage status, eligible count by metric, confidence, values and method link. Insufficient evidence reveals no count. For filtered comparisons include only jointly visible data. A detail must match the color and filter that produced it.
- A separate bounty switch adds outlined markers with amount, carrier, eligibility and expiry in Manila time. A bounty is a sampling opportunity, never proof of a dead zone. Ask for sign-in only when the visitor selects personal eligibility or Measure. Highlight any roster limitation.
- On API failure show the last completed public snapshot, clearly dated and marked offline. Keep at most two cached weekly overlays, exclude private account information and hide stale offers when offline. Without a basemap show the accessible list. A loading error must never overwrite a good result with an apparent outage.

## Data and interfaces

`GET /map/areas` lists public places, supported carriers and releases. `GET /map/cells?area=…&week=…&carrier=…&band=…&context=…&metric=…` returns only public summaries keyed by resolution 8 cell. Validate filters and limit requests to one configured parent area per call. Return method, release ID, unit and public-content ETag. Generate polygons from the same H3 version as the server. Cache by complete filter tuple and release ID. Discard a stale response to an earlier filter choice.

Consume `GET /bounties` separately. Never transmit subscriber, wallet, reading or offer-roster attributes to Mapbox. The map owns viewport and filter preferences locally and no private database tables.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/public_map/` is `cargo test --manifest-path backend/Cargo.toml --test public_map`.

Run `npm --prefix mobile test -- --runInBand public-map`, screenshot and screen-reader checks on two Android devices and integration tests against the frozen coverage fixture.

## Success criteria

- E1 works with all permissions refused. E3 shows a confirmed gap, a neighboring unknown cell and an outside-pilot location as three distinct states.
- Rapidly switching from carrier A to B remains on B even if A returns last. E5 agrees with an equivalent report.
- Indoor filtering cannot expose a suppressed group. Switching from latency to speed changes units, legend and values together.
- With cached data and the API offline the date remains visible and stale offers disappear. With no cache the user sees a retryable error.
- A pilot area overlay renders within 3 seconds at p95 over 30 warm-basemap trials on a target Android device with 10 Mbps and 100 ms simulated latency.

## Boundaries

Always pair color with a label or pattern. Ask first before adding location history or third-party analytics. Never show a point representing an individual's test.

## Out of scope (deferred)

Route tracking, offline basemap downloads and nationwide tile serving need separate cost and privacy assessment.

## Open questions

Which neighborhood labels and translations should be included in the pilot's local search index?
