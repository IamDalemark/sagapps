# Sagapps · Area reports and comparisons — V1

**Approved** · [`reports`](capability-map.md) · Depends on [`coverage`](SPEC-coverage.md), [`buyer-access`](SPEC-buyer-access.md)

## Objective

Give a site selector, network planner or LGU a defensible answer about a specific area, including the limits of the evidence behind any comparison.

## Buyer journey

1. Select an allowlisted resolution 7 area and a released week. Show the boundary, report method, release time and whether any publishable metrics exist. A preview uses only public information. If nothing qualifies, display insufficient evidence and disable checkout.
2. Offer the simulated single report or area pass. After confirmation fetch the authorized report. Handle pending, expired, revoked, delayed and quarantined states. Never display a paid result from a different buyer's cache.
3. Show carrier columns with service failure rate, download, upload, latency, separate signal metrics, context, sample counts and time bands. List observed dead-zone cells with their confidence labels. Show the count of publishable cells against the configured area cell count. Suppressed values remain unknown.
4. Compare carriers only over identical visible cell, week, band, context and metric combinations. Use the intersection for comparisons and display its size. With no intersection show no comparable evidence. A peak-hour comparison holds cell, carrier, week, context and metric constant while varying band. Never rank by missing data.
5. Provide an accessible table and a UTF-8 CSV export with the same figures. State the sampling method, cutoffs, test endpoint limitations, reporting units, aggregation method and that subscribers self-select. Include a stable digest of the released rows and explain that chain inclusion alone does not certify the report calculation.

## Data and interfaces

`GET /reports/preview?area=…&week=…` returns eligibility and release summary. `POST /reports` requires a buyer grant, area, week and permitted fixed filters. Call `canRead` before reading the frozen snapshot. Persist `report_runs` with owner, grant, canonical parameters, release ID, methodology version, digest and status. A repeated request for the same release and parameters returns the same logical export.

`GET /reports/{id}` and `GET /reports/{id}/csv` recheck owner, entitlement, release status and expiry each time. Never issue a permanent download URL. Stream from a frozen snapshot with private no-store caching. Use a fixed column allowlist, escaped text and safe handling of spreadsheet formula prefixes. Remove expired report references when grants lapse. No raw reading joins or flexible SQL.

CSV fields are release ID, week start, area, cell, carrier, band, context, metric, unit, value, sample count, confidence and status. Sort by cell, carrier, band, context and metric. Use empty numeric fields for suppressed values. The metadata view supplies the digest and methodology. No person, installation, wallet, probe or individual timestamp column.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/reports/` is `cargo test --manifest-path backend/Cargo.toml --test reports`.

Use frozen golden CSV and JSON fixtures, export schema checks and access-control integration tests.

## Success criteria

- E5 matches map values and units for identical filters. Exporting twice against a frozen release yields identical bytes.
- With carrier A in cells 1 and 2 and B in cells 2 and 3, only cell 2 contributes to the paired comparison. Non-overlap gives no ranking.
- A four-person slice stays suppressed in the preview, detail, CSV and comparison. Arbitrary geometry and unsupported filters fail validation.
- Changing report ID, account, area, week or grant expiry cannot leak results. Revocation after creation blocks subsequent downloads.

## Boundaries

Always display the period and limitations alongside comparisons. Ask first before adding an export column or new granularity. Never sell movement history, private receipts or individual records.

## Out of scope (deferred)

PDF generation, custom polygons, raw feeds and a standalone buyer portal need separate product and privacy review.

## Open questions

Which comparison matters most to the first buyer, site selection, service gaps or carrier performance by time of day?
