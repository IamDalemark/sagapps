# Android verification

Evidence from 13 December 2026. The emulator observations use simulated radio data and the unconfigured map state. They are excluded from field results.

| Environment | Observations | Still to verify |
| --- | --- | --- |
| Small_Phone AVD, sdk_gphone64_arm64, API 36, Android 16 | JDK 17 ARM64 debug build installed. Guest launched with no prompt. Location and phone state stayed denied. The manual check returned unavailable. A temporary emulator phone-state grant returned Wi-Fi, NR and a simulated −116 dBm reading. The grant was revoked and verified. All four native radio state tests passed. | Public Mapbox token and reachable HTTPS service required for a live map. |
| Physical Android 12+ phone | No connected hardware during this run | Denial, real cellular service, no service, airplane mode, battery limits and app termination |
| Second physical model with dual SIM | No connected hardware during this run | Active subscription, route change, disabled data and carrier ambiguity |

The one-shot diagnostic reads on demand. It does not create a measurement, infer a dead zone, or award tokens. Record only device model, Android version, permission and transport state, and expected versus observed behavior. Exclude exact coordinates, SIM numbers and subscriber identifiers.

## Installation signing

Two clean installs of the dedicated Android instrumentation APK on the Small_Phone API 36 emulator each began without an existing Keystore alias. Within each installation the public key stayed stable and the signature verified. The Android debug assembly and radio unit tests passed. This checks the key lifecycle on the emulator. A physical-device assessment is still open.

## Background collection

Automated checks exercised explicit start, permission denial, separate speed-test consent, 30-minute spacing across a JavaScript restart, withdrawal during capture, remote revocation and stale task cleanup. The Android debug manifest includes the location foreground service and its permissions. While the service runs, the Android notification opens Sagapps, where the Stop control stays visible across screens.

On the Pixel 9 Android 16 emulator, the rebuilt app started foreground collection, kept Stop available after backgrounding and removed the control when stopped. After a second start and force-stop, relaunch showed the Start control and Android reported no running Sagapps location service. The build keeps the task’s location fixes in nonpersistent Android jobs.

On each physical model, verify that a user can start collection while Sagapps is visible, send the app to the background, reopen it through the notification and stop before any new capture or probe. Then force-stop and relaunch. Confirm that the last saved reading is still shown in Manila time, the service stays stopped, and an explicit restart respects any remaining part of the 30-minute interval. Both models are pending.

## Measurement rehearsal

Maestro passed the airplane-mode and withdrawal flow on a disposable Pixel 9 Android 16 emulator with a synthetic enrolled account and the local HTTPS API. Measure rejected the airplane-mode observation. History showed an empty queue and no accepted readings. The local database reported zero readings and zero probe sessions for the account. After withdrawal, Measure directed the contributor to Settings and hid the speed-test action.

The synthetic radio cases cover Wi-Fi, disabled data and transport changes. The local suite also covers lost-response retry with the original reading and H3-only payloads. Verify those cases and inspect stored queue contents on the physical models before closing M12. Run the emulator flow with a fresh enrolled local account and supply its synthetic credentials through `MAESTRO_MEASURE_EMAIL` and `MAESTRO_MEASURE_PASSWORD`.

## Public map, accessibility and offline cache

Automated Jest component tests verified the color-independent status labels across `Legend`, `AreaList`, `Detail`, and `Offers`, the two-release SQLite cache eviction cap, delayed-response suppression, tile-failure fallback to the accessible area list, and hiding stale offers while offline.

On 14 December 2026, ADB reported no connected devices. Maestro was available in the local cache, and the public Mapbox token is configured locally and the test build still needs a reachable HTTPS API origin. Both physical Android models still need the Maestro rehearsal, 30 warm-basemap trials at 10 Mbps and 100 ms RTT, and manual TalkBack and offline results. See [map-performance.md](map-performance.md).
