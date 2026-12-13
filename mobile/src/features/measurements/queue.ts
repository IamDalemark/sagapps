import * as SecureStore from "expo-secure-store";
import { deleteDatabaseAsync, openDatabaseAsync, type SQLiteDatabase } from "expo-sqlite";
import { requestId } from "../../../modules/radio";
import { observationDigest } from "../../boundaries";
import { bindCollection } from "../identity/collection";
import { signObservation } from "../identity/installation";
import type { ReadingPayload } from "./capture";

const DATABASE = "sagapps-readings.db";
const KEY = "sagapps.readings.v1";
const MAX_AGE = 48 * 3600_000;
const CAPACITY = 200;
const fields = [
  "reading_id", "installation_id", "consent_revision", "captured_at", "cell",
  "accuracy_m", "carrier", "radio", "context", "automatic", "outcome", "signal_type",
  "signal_dbm", "download_kbps", "upload_kbps", "latency_ms", "probe_id",
  "null_reason", "outage_seconds",
] as const satisfies readonly (keyof ReadingPayload)[];

export type QueueScope = { origin: string; account: string };
export type PendingReading = { envelope: { payload: ReadingPayload; signature: string }; digest: string };
export type Resolution = { id: string; status: "accepted" | "rejected" | "conflict" };
type State = { scope: QueueScope; items: PendingReading[]; expired: number; discarded: number };
const empty = (scope: QueueScope): State => ({ scope, items: [], expired: 0, discarded: 0 });
const captureTime = (item: PendingReading) => Date.parse(item.envelope.payload.captured_at);
let generation = 0;
let work: Promise<unknown> = Promise.resolve();

function serialize<T>(operation: () => Promise<T>): Promise<T> {
  const next = work.then(operation);
  work = next.catch(() => undefined);
  return next;
}

async function removeDatabase() {
  try {
    await deleteDatabaseAsync(DATABASE);
  } catch (error) {
    if (!(error instanceof Error && "code" in error && error.code === "ERR_DATABASE_NOT_FOUND")) throw error;
  }
}

bindCollection({
  stop() { generation++; },
  discard() {
    return serialize(async () => {
      if (!await SecureStore.getItemAsync(KEY)) return;
      // Erase the decryption key before removing the SQLite file.
      await SecureStore.deleteItemAsync(KEY);
      await removeDatabase();
    });
  },
});

async function withQueue<T>(
  create: boolean,
  apply: (state: State | null, db?: SQLiteDatabase, original?: string) => T | Promise<T>,
): Promise<T> {
  let key = await SecureStore.getItemAsync(KEY);
  if (key === null && !create) return apply(null);
  if (key === null) {
    await removeDatabase();
    key = (requestId() + requestId()).replace(/-/g, "");
    if (!/^[a-f0-9]{64}$/.test(key)) throw new Error("Queue key unavailable");
    await SecureStore.setItemAsync(KEY, key);
  }
  if (!/^[a-f0-9]{64}$/.test(key)) throw new Error("Invalid queue key");
  const db = await openDatabaseAsync(DATABASE, { useNewConnection: true });
  try {
    await db.execAsync(`PRAGMA key = '${key}'`);
    const cipher = await db.getFirstAsync<{ cipher_version: string }>("PRAGMA cipher_version");
    if (!cipher?.cipher_version) throw new Error("Encrypted storage unavailable");
    // Clear freed content when expired or resolved items leave the encrypted queue.
    await db.execAsync("PRAGMA secure_delete = ON");
    await db.execAsync("CREATE TABLE IF NOT EXISTS queue (id INTEGER PRIMARY KEY CHECK (id = 1), state TEXT NOT NULL)");
    const row = await db.getFirstAsync<{ state: string }>("SELECT state FROM queue WHERE id = 1");
    return await apply(row ? JSON.parse(row.state) : null, db, row?.state);
  } finally {
    await db.closeAsync();
  }
}

function update<T>(scope: QueueScope, create: boolean, apply: (state: State) => T) {
  return withQueue(create, async (saved, db, original) => {
    const matches = saved?.scope.account === scope.account && saved.scope.origin === scope.origin;
    const state = matches ? saved : empty(scope);
    const now = Date.now();
    const live = state.items.filter(item => now - captureTime(item) <= MAX_AGE);
    state.expired += state.items.length - live.length;
    state.items = live;
    const result = apply(state);
    const next = JSON.stringify(state);
    if (db && (matches || create) && next !== original) {
      await db.runAsync("INSERT OR REPLACE INTO queue (id, state) VALUES (1, ?)", next);
    }
    return result;
  });
}

export function queuedScope(origin: string) {
  return serialize(() => withQueue(false, state => state?.scope.origin === origin ? state.scope : null));
}

export async function enqueue(scope: QueueScope, payload: ReadingPayload, signal?: AbortSignal): Promise<boolean> {
  const started = generation;
  if (signal?.aborted) return false;
  if (Object.keys(payload).length !== fields.length || fields.some(field => !Object.hasOwn(payload, field))) {
    throw new TypeError("Invalid reading payload");
  }
  const time = Date.parse(payload.captured_at);
  if (!Number.isFinite(time) || Date.now() - time > MAX_AGE) return false;
  const digest = observationDigest(payload).keccak256;
  const signature = await signObservation(payload);
  return serialize(async () => {
    if (started !== generation || signal?.aborted) return false;
    return update(scope, true, state => {
      if (started !== generation || signal?.aborted || Date.now() - time > MAX_AGE) return false;
      const previous = state.items.find(item => item.envelope.payload.reading_id === payload.reading_id);
      if (previous) return previous.digest === digest;
      if (state.items.length >= CAPACITY) {
        state.discarded++;
        return false;
      }
      state.items.push({ envelope: { payload, signature }, digest });
      state.items.sort((a, b) => captureTime(a) - captureTime(b));
      return true;
    });
  });
}

export function pending(scope: QueueScope) {
  return serialize(() => update(scope, false, state => state.items));
}

export function queueSummary(scope: QueueScope) {
  return serialize(() => update(scope, false, state => ({
    queued: state.items.length, expired: state.expired, discarded: state.discarded,
  })));
}

export function resolvePending(scope: QueueScope, resolutions: readonly Resolution[]) {
  const byId = new Map(resolutions.map(result => [result.id, result.status]));
  return serialize(() => update(scope, false, state => {
    state.items = state.items.filter(item => {
      const status = byId.get(item.envelope.payload.reading_id);
      if (status === "conflict" || status === "rejected") state.discarded++;
      return status === undefined;
    });
  }));
}
