# Android measurement contract

The signed content is the inner payload. Serialize its original JSON fields with RFC 8785 and sign the resulting UTF-8 bytes using P-256 SHA256withECDSA. Send a DER signature as hex. The server also computes Keccak-256 over the same canonical bytes. All numeric fields use integer units. Generate lower-case UUIDs. Retain the same ID, timestamp and signature on retries.

POST /v1/readings accepts an authenticated JSON object with 1–20 items and an Idempotency-Key header. An example with deliberately non-working identifiers and a placeholder signature follows.

```json
{
  "items": [{
    "payload": {
      "reading_id": "00000000-0000-4000-8000-000000000111",
      "installation_id": "00000000-0000-4000-8001-000000000001",
      "consent_revision": 1,
      "captured_at": "2026-12-13T16:00:00Z",
      "cell": "886875202bfffff",
      "accuracy_m": 35,
      "carrier": "Globe",
      "radio": "unknown",
      "context": "unknown",
      "automatic": false,
      "outcome": "no_service",
      "signal_type": null,
      "signal_dbm": null,
      "download_kbps": null,
      "upload_kbps": null,
      "latency_ms": null,
      "probe_id": null,
      "null_reason": "no_service",
      "outage_seconds": 34
    },
    "signature": "EXAMPLE"
  }]
}
```

- Carrier labels are Globe, Smart and DITO. Radio is LTE, NR or unknown. Context is indoor, outdoor or unknown. Automatic captures require unknown.
- For no_service require two eligible observations at least 30 seconds apart and the service state checks from the specification. Set outage_seconds to the observed interval. No other outcome uses this field.
- For signal_only supply signal_type (lte_rsrp or nr_ss_rsrp), a matching radio and signal_dbm. Set null_reason to passive. Do not send speed values or a probe ID.
- For measured supply positive download_kbps, upload_kbps, nonnegative latency_ms and a completed probe_id. Supply signal fields together or set both null with null_reason set to signal_unavailable. Set null_reason to null when all metrics are present.
- Never transmit a coordinate, SIM identifier or cell tower ID. The H3 cell must be in the pilot allowlist. All keys shown above are required, including explicit nulls.

A 200 response contains an items array in request order. Each result carries status (accepted, rejected or conflict), reading_id when parsable, and reason for rejected items. A repeated accepted item returns accepted. Retry failed requests with their original IDs. Never repeat a permanently rejected item without a new measurement. GET /v1/me/readings provides owner-only history with limit and optional cursor.
