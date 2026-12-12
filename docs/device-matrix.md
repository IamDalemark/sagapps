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
