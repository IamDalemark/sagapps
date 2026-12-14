# Integrated journey evidence

## Local checks on 14 December 2026

The Rust tests use the project's dedicated loopback test database and a fresh PostgreSQL schema per journey. They seed synthetic accounts, sessions and installations. They send signed observations through the HTTP router with capture timestamps one hour before upload. A test clock advances to publication and simulated checkout. The worker tests reset delivery checkpoints to exercise replay. The test schemas are dropped after the assertions.

Run with the local database variables from [development setup](development.md).

```sh
cargo test --manifest-path backend/Cargo.toml --locked --test journeys
```

All three journeys passed. No phone data or real purchases were involved.

| Scenario | Observed result |
| --- | --- |
| J01 | Anonymous map catalog loaded. Two contributors opted in. Upload retries and verification replay produced two verified facts and two verification events. After withdrawal a stale-consent upload was rejected. Both observations stayed suppressed. |
| J02 | Two, four and five contributors each exercised 360 requests covering three carriers, every band and context including unfiltered selections, and six metrics. Under five yielded no values or counts. Five matching failures yielded 100% failure, five observations and an observed dead zone. Speed remained absent. The empty neighbor stayed unknown. |
| J03 | One simulated PHP 500 area-week order unlocked its report. The other area returned HTTP 403. Map, report detail and CSV agreed on the five failures. Repeating confirmation and replaying worker deliveries retained one pool and the balances below. |

| Test SGP | Per contributor | All five |
| --- | ---: | ---: |
| Base | 1.000000 | 5.000000 |
| Bonus | 2.000000 | 10.000000 |
| Simulated revenue share | 4.000000 | 20.000000 |
| Outstanding | 7.000000 | 35.000000 |
| Reserved | 0.000000 | 0.000000 |
| Paid | 0.000000 | 0.000000 |

The [contract demonstration](contract-defense.md) uses a separate disposable chain. It does not settle the database balances above.

## Android verification still open

Maestro syntax checks passed for all four flows. ADB showed no attached phone and the Expo build lacked a reachable HTTPS API origin. M12 and the device portions of J01–J03 remain open. The database tests do not exercise Android permissions, radio state, SQLite or the share sheet.

Use a disposable installation, an isolated HTTPS pilot service and synthetic accounts. The Rust fixtures are temporary and do not seed the phone service. Record model, Android version, build, observed results and any deviations in the device matrix. Keep logs redacted.

1. For `maestro test e2e/guest.yaml`, supply `MAESTRO_MEASURE_EMAIL` and `MAESTRO_MEASURE_PASSWORD` for a fresh enrolled account. The flow clears app data. Seed a published release. Provide an eligible in-service pilot signal and block only reading uploads at the test API so one reading stays queued until withdrawal. Confirm no accepted reading after the block is removed.
2. Run `maestro test e2e/offline.yaml` concurrently on two distinct signed-in, opted-in phones with empty history and queues. Load Measure online. During the 15-second preparation window, use a controlled carrier outage with the same cell, carrier, context and band, a ready SIM, location available and no active route. Airplane mode is ineligible. Restore connectivity once both phones show one queued observation. Have the test service drop the first successful upload response per device. Check both verification results and inspect the released map for suppression.
3. For `maestro test e2e/coverage.yaml`, seed the latest Globe release with five corroborated failures in cell `8868752039fffff` and no observations in `886875203bfffff`. Check the service labels and cell details. The Rust suite covers the full filter matrix.
4. For `maestro test e2e/reports.yaml`, enable the matching catalog release, set `MAESTRO_REPORT_WEEK` to its Monday date, and sign in as a fresh synthetic buyer. Stop at the share sheet and dismiss it without sending anything. Compare the simulated order and the five contributor balances to the table.
