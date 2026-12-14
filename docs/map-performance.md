# Public map performance and accessibility

A06 requires 30 warm-basemap trials per target Android model at 10 Mbps and 100 ms RTT, with overlay p95 at or below 3,000 ms. Both models also need the Maestro rehearsal, a manual TalkBack pass, and an offline check. See the [public-map specification](../spec/SPEC-public-map.md).

## Setup

Use the same revision, build variant, and frozen synthetic release on both models. Configure a reachable HTTPS API origin and a restricted public Mapbox token as described in [development.md](development.md). The default Iloilo area and carrier should include published service readings in more than one category, at least one insufficient-evidence cell, and an active public bounty. Use synthetic accounts and readings only.

Build the test app with `EXPO_PUBLIC_MAP_BENCHMARK=1` and verify it opens the guest map without Metro prompts. Use a shaped Wi-Fi connection for the device. Confirm 10 Mbps and 100 ms round-trip latency independently, and record how they were measured. A USB connection to ADB is fine. The app's map traffic must use the shaped connection. Ensure airplane mode takes the device offline during the separate Maestro rehearsal.

## Collect evidence on each Android model

1. Launch the map and let Mapbox load its tiles at the default pilot extent. Keep the map tiles cached throughout the run. The script performs an extra unscored warm-up and force-stops Sagapps between measured trials without clearing app data.
2. Run the native benchmark and keep its output with the test revision and measured network profile:

   ```sh
   python3 e2e/map_benchmark.py --serial "$ANDROID_SERIAL" > map-benchmark.jsonl
   ```

   The timer starts at guest screen initialization and stops at the first fully rendered Mapbox frame that contains a coverage polygon. A native rendered-feature query confirms the polygon is on screen. The timing excludes the confirmation query and includes the network and rendering work after guest screen initialization. The log contains only elapsed time. The script reports every trial, median, nearest-rank p95, and max, and exits unsuccessfully if any trial times out or p95 exceeds 3,000 ms.
3. Run the guest and offline rehearsal and record its outcome:

   ```sh
   maestro --device "$ANDROID_SERIAL" test e2e/map.yaml
   ```

4. Enable TalkBack and navigate without location permission. In reading order, check that it announces the carrier, week, units, filter states, and the legend's service labels. Navigate via the area and cell list, select a cell, and confirm its announced status matches the legend and detail. Confirm an insufficient-evidence cell exposes no suppressed counts. Compare carriers and toggle gap opportunities. Repeat the offline pass with TalkBack and confirm the cached publication date, age, retry action and fallback list are reachable and stale offers are hidden. Record expected and observed behavior and any blocked step. Restore the device's accessibility and connectivity settings after the run.

## Results

| Android model and version | Measured network | Trials | Median / p95 / max | Maestro and offline | TalkBack |
| --- | --- | ---: | --- | --- | --- |
| Physical Android 12+ phone | Pending | 0 / 30 | Pending | Pending | Pending |
| Second physical dual-SIM phone | Pending | 0 / 30 | Pending | Pending | Pending |

A06 remains open. ADB found no connected hardware on 14 December 2026. Maestro was found in the local cache, but the public Mapbox token is configured locally and the HTTPS API origin is still missing. No device timings or TalkBack results were collected.
