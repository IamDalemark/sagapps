import * as SQLite from "expo-sqlite";
import * as SecureStore from "expo-secure-store";
import { pauseAndDiscard } from "../identity/collection";
import { signObservation } from "../identity/installation";
import { enqueue, pending, queueSummary, resolvePending } from "./queue";

jest.mock("expo-sqlite", () => ({
  openDatabaseAsync: jest.fn(), deleteDatabaseAsync: jest.fn(),
}));
jest.mock("expo-secure-store", () => ({
  getItemAsync: jest.fn(), setItemAsync: jest.fn(), deleteItemAsync: jest.fn(),
}));
jest.mock("../../../modules/radio", () => ({
  requestId: () => "550e8400-e29b-41d4-a716-446655440000",
}));
jest.mock("../identity/installation", () => ({ signObservation: jest.fn() }));

const origin = "https://pilot.example";
const scope = { origin, account: "member" };
const now = Date.UTC(2026, 11, 13, 4);
const payload = {
  reading_id: "00000000-0000-4000-8000-000000000110",
  installation_id: "00000000-0000-4000-8000-000000000111",
  consent_revision: 1, captured_at: new Date(now).toISOString(),
  cell: "886875202bfffff", accuracy_m: 45, carrier: "Globe",
  radio: "unknown", context: "unknown", automatic: false, outcome: "no_service",
  signal_type: null, signal_dbm: null, download_kbps: null, upload_kbps: null,
  latency_ms: null, probe_id: null, null_reason: "no_service", outage_seconds: 35,
} as const;

let key: string | null;
let record: string | null;
const db = {
  closeAsync: jest.fn(),
  execAsync: jest.fn(),
  getFirstAsync: jest.fn(),
  runAsync: jest.fn(),
};

beforeEach(() => {
  key = null;
  record = null;
  jest.spyOn(Date, "now").mockReturnValue(now);
  jest.mocked(SecureStore.getItemAsync).mockImplementation(async () => key);
  jest.mocked(SecureStore.setItemAsync).mockImplementation(async (_, next) => { key = next; });
  jest.mocked(SecureStore.deleteItemAsync).mockImplementation(async () => { key = null; });
  jest.mocked(SQLite.deleteDatabaseAsync).mockImplementation(async () => { record = null; });
  jest.mocked(SQLite.openDatabaseAsync).mockResolvedValue(db as unknown as SQLite.SQLiteDatabase);
  jest.mocked(signObservation).mockResolvedValue("3044022001");
  db.getFirstAsync.mockImplementation(async (sql: string) => {
    if (sql.includes("cipher_version")) return { cipher_version: "4.9.0" };
    return record ? { state: record } : null;
  });
  db.runAsync.mockImplementation(async (_sql: string, state: string) => { record = state; });
});

it("signs before storage and reopens the same encrypted items with their original digest", async () => {
  expect(await enqueue(scope, payload)).toBe(true);
  expect(signObservation).toHaveBeenCalledWith(payload);
  const [item] = await pending(scope);
  expect(item).toEqual({
    envelope: { payload, signature: "3044022001" }, digest: expect.stringMatching(/^0x[\da-f]{64}$/),
  });
  expect(db.execAsync).toHaveBeenCalledWith(expect.stringMatching(/^PRAGMA key = '\d/));
  expect(db.execAsync).toHaveBeenCalledWith("PRAGMA secure_delete = ON");
  expect(db.closeAsync).toHaveBeenCalledTimes(2);
});

it("fails closed if the Android binary lacks SQLCipher", async () => {
  db.getFirstAsync.mockResolvedValue(null);
  await expect(enqueue(scope, payload)).rejects.toThrow("Encrypted storage unavailable");
  expect(db.runAsync).not.toHaveBeenCalled();
  expect(await pending({ origin, account: "another member" }).catch(() => [])).toEqual([]);
});

it("rejects extra fields before signing and caps the queue at 200 earliest readings", async () => {
  await expect(enqueue(scope, { ...payload, latitude: 10 } as typeof payload))
    .rejects.toThrow("Invalid reading payload");
  expect(signObservation).not.toHaveBeenCalled();
  for (let index = 0; index < 201; index++) {
    const reading_id = `00000000-0000-4000-8000-${String(index).padStart(12, "0")}`;
    expect(await enqueue(scope, { ...payload, reading_id })).toBe(index < 200);
  }
  expect(await queueSummary(scope)).toEqual({ queued: 200, expired: 0, discarded: 1 });
});

it("expires by capture time and removes finished items without rewriting survivors", async () => {
  await enqueue(scope, payload);
  const newer = { ...payload, reading_id: "new", captured_at: new Date(now + 1000).toISOString() };
  await enqueue(scope, newer);
  const newest = { ...newer, reading_id: "discarded" };
  await enqueue(scope, newest);
  await resolvePending(scope, [{ id: "discarded", status: "rejected" }]);
  jest.mocked(Date.now).mockReturnValue(now + 48 * 3600_000 + 1);
  expect((await pending(scope)).map(item => item.envelope.payload)).toEqual([newer]);
  expect(await queueSummary(scope)).toEqual({ queued: 1, expired: 1, discarded: 1 });
});

it("keeps queues private across accounts and origins", async () => {
  await enqueue(scope, payload);
  expect(await pending({ ...scope, origin: "https://other.example" })).toEqual([]);
  expect(await pending({ ...scope, account: "other" })).toEqual([]);
  expect(await pending(scope)).toHaveLength(1);
});

it("discards offline and prevents a signature in flight from refilling the queue", async () => {
  await enqueue(scope, payload);
  let signed!: (signature: string) => void;
  jest.mocked(signObservation).mockImplementationOnce(() => new Promise(resolve => { signed = resolve; }));
  const stale = enqueue(scope, { ...payload, reading_id: "late" });
  await pauseAndDiscard();
  signed("3044022001");
  expect(await stale).toBe(false);
  expect(key).toBeNull();
  expect(record).toBeNull();
  expect(await queueSummary(scope)).toEqual({ queued: 0, expired: 0, discarded: 0 });
});
