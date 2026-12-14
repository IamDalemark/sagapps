import { keccak_256 } from "@noble/hashes/sha3";
import { bytesToHex, utf8ToBytes } from "@noble/hashes/utils";
import canonicalize from "canonicalize";

// Emscripten probes UTF-16LE during import. Expo's decoder supports UTF-8
// only. Select H3's built-in decoder for this synchronous load and restore
// the runtime descriptor before returning control to any other code.
function loadH3(): typeof import("h3-js") {
  const decoder = Object.getOwnPropertyDescriptor(globalThis, "TextDecoder");
  try {
    if (decoder?.configurable) {
      Object.defineProperty(globalThis, "TextDecoder", { configurable: true, value: undefined });
    }
    // eslint-disable-next-line @typescript-eslint/no-require-imports -- static imports run before the decoder guard
    return require("h3-js");
  } finally {
    if (decoder?.configurable) Object.defineProperty(globalThis, "TextDecoder", decoder);
  }
}
const { cellToBoundary, cellToLatLng, cellToParent, latLngToCell } = loadH3();

export function pilotCellBoundary(cell: string) {
  return cellToBoundary(cell, true);
}

export function pilotCellCenter(cell: string): [number, number] {
  const [lat, lng] = cellToLatLng(cell);
  return [lng, lat];
}

export function pilotCell(latitude: number, longitude: number) {
  if (!(Math.abs(latitude) <= 90 && Math.abs(longitude) <= 180)) {
    throw new RangeError("Invalid coordinates");
  }
  const cell = latLngToCell(latitude, longitude, 8);
  return { cell, parent: cellToParent(cell, 7) };
}

export function manilaWeek(instant: Date) {
  // Use UTC arithmetic on Manila civil time so a device's own zone never applies.
  const local = new Date(instant.getTime() + 8 * 3600_000);
  const daysSinceMonday = (local.getUTCDay() + 6) % 7;
  local.setUTCDate(local.getUTCDate() - daysSinceMonday);
  return local.toISOString().slice(0, 10);
}

function validate(value: unknown): void {
  if (value === null || typeof value === "boolean" || Number.isSafeInteger(value)) return;
  // Unicode mode matches lone surrogates and leaves valid pairs intact.
  if (typeof value === "string" && !/[\uD800-\uDFFF]/u.test(value)) return;
  if (Array.isArray(value)) {
    for (const item of value) validate(item);
    return;
  }
  if (typeof value === "object" && Object.getPrototypeOf(value) === Object.prototype) {
    for (const [key, item] of Object.entries(value)) {
      validate(key);
      validate(item);
    }
    return;
  }
  throw new TypeError("Expected JSON values with integer units and valid Unicode");
}

export function observationDigest(payload: Record<string, unknown>) {
  validate(payload);
  const canonical = canonicalize(payload);
  if (!canonical) throw new TypeError("Missing observation");
  return { canonical, keccak256: "0x" + bytesToHex(keccak_256(utf8ToBytes(canonical))) };
}
