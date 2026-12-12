# Sagapps · Mobile measurements and offline sync — V1

**Approved** · [`measurements`](capability-map.md) · Depends on [`identity`](SPEC-identity.md)

## Objective

Collect useful cellular evidence with explicit consent and bounded cost, including when a phone cannot reach the server. A participant should understand why a scheduled reading was skipped.

## Capture contract

The Measure screen shows network, estimated data cost, last result, next eligible window and pause. Before a manual test offer indoor, outdoor or unknown. Automatic samples use unknown. Do not infer indoor status from GPS quality.

1. Start background work only from an explicit action while visible. Use a development build with [Expo Location and TaskManager](https://docs.expo.dev/versions/v55.0.0/sdk/location/), Android location foreground service permissions and a persistent stop action. Target one opportunity every 30 minutes at most. The OS may delay or terminate work. Show last capture and require reopening after termination. Never promise a fixed schedule.
2. Check active grant, precise permission, configured area, fix age ≤60 seconds and reported accuracy ≤100 m. Convert to H3 locally. Skip on missing permission, battery below 20% when unplugged, battery saver, roaming, airplane mode or a disabled data SIM. Do not connect when the mobile data route is ambiguous.
3. Use a small Kotlin adapter to identify the active data subscription, serving operator, radio type, service state and [signal observations](https://developer.android.com/reference/android/telephony/TelephonyManager#getSignalStrength()). Use fresh timestamped callbacks where available. Record LTE RSRP or NR SS-RSRP in dBm with metric type. Older than 60 seconds, cached with unknown age or unavailable means null. No SIM serial, tower ID, phone number or IMEI.
4. For an active test require a stable [cellular transport](https://developer.android.com/reference/android/net/NetworkCapabilities) before and after each probe. Skip Wi-Fi, VPN and tethered paths. Backend serves a fresh nonce and uncached random bytes. Take median of three small HTTPS round trips on a warm connection. Time a 512 KiB download and 128 KiB upload with a monotonic clock, reporting floor(bytes × 8 / elapsed milliseconds) in decimal kbps. Use the server's receipt of the upload. Abort after 15 seconds total. Label as a short test to the Sagapps endpoint, with possible slow-start bias.
5. Allow at most four automatic active tests per Manila day and at least two hours between them. Reserve payload bytes before starting. Cap all manual and automatic probe payloads together at 5 MiB/day per installation, including partial transfers and retries. Reserve the maximum expected request and response body bytes, debit actual bytes after completion and retain the full reservation when interrupted. Show remaining allowance and warn that transport overhead and map traffic are extra. No automatic speed tests without the extra toggle. A passive sample may still measure signal.
6. Without service, persist a candidate only after two out-of-service observations ≥30 seconds apart in the same cell with an enabled, known home data SIM, airplane mode off and no alternative route. Mark speeds and latency null. Endpoint failures, handovers, disabled data, missing permissions and unknown operator alone never count as no service. Record a timeout as inconclusive or retain an independently usable radio observation.
7. Sign the RFC 8785 canonical observation payload with the registered installation key. Keep the signature outside that payload. Use the same Keccak-256 digest of the canonical payload for local history, ingestion deduplication and the private receipt. Queue locally encrypted, capped at 200 entries and 48 hours. Retry oldest first with backoff on connectivity, including over Wi-Fi for sync only. Preserve original IDs and time. Display pending, expired and discarded counts and wipe as consent requires.

## Data and interfaces

`POST /probes` issues a one-use challenge bound to the installation. `GET /probes/{id}/ping`, `GET /probes/{id}/download` and `POST /probes/{id}/upload` record timing and byte receipts. Require authentication and rate limits. Do not persist transferred content. Use independent endpoint health monitoring to flag unreliable test windows.

`POST /readings` accepts up to 20 signed items, with an independent disposition per ID. The envelope includes reading ID, installation ID, consent revision, capture UTC, cell, accuracy, carrier, radio, context, outcome, nullable signal type and value, download and upload kbps, latency ms, null reasons, service-state evidence and optional probe ID. The server derives account, receipt time and area. Reject unknown fields, impossible units, invalid signatures, reused probes, captures older than 48 hours or over five minutes in the future. A duplicate ID with an identical digest returns the original result. A differing digest conflicts.

Own `readings` and `probe_sessions`. Emit `ReadingAccepted` with an opaque ID. Provide `evidence(id)` to verification and `GET /me/readings` for paged owner history. A disposition of accepted means received for checking. The History UI joins the separate decision and earnings views by private ID.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/measurements/` is `cargo test --manifest-path backend/Cargo.toml --test measurements`.

Exercise a deterministic radio adapter, clock, local queue and server receipts. Compare the native adapter against two physical devices with cellular service enabled and disabled.

## Success criteria

- A 524,288-byte download in 1,024 ms yields 4,096 kbps. A route change during upload disqualifies the active result.
- Four scheduled tests prevent a fifth that day. An exhausted byte budget blocks further probes across app restarts.
- A true offline pair syncs once after reconnection in E2. Airplane mode, stale signal, a failed endpoint and Wi-Fi each avoid a false outage.
- A stopped or revoked service sends no new tests. Unavailable signal never appears as zero. Inspection of payloads, logs and the local queue finds no exact coordinates.

## Boundaries

Always check permission and budget immediately before each probe. Ask first before increasing background frequency or probe sizes. Never silently fall back to a noncellular test.

## Out of scope (deferred)

Continuous traces, precision drive testing and automatic indoor detection would increase privacy or battery cost.

## Open questions

Can the selected Android models reliably expose fresh radio information and distinguish loss of service from disabled data?
