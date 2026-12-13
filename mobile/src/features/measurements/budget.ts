import * as SecureStore from "expo-secure-store";

const dailyLimit = 5 * 1024 * 1024;
const automaticLimit = 4;
const automaticSpacing = 2 * 3600_000;
const manilaOffset = 8 * 3600_000;
const dayMs = 24 * 3600_000;

type Ledger = {
  day: number;
  used: number;
  automatic: number;
  lastAutomaticAt: number | null;
};

let pending: Promise<unknown> = Promise.resolve();

function serialize<T>(action: () => Promise<T>): Promise<T> {
  const next = pending.then(action, action);
  pending = next;
  return next;
}

function manilaDay(at: number) {
  return Math.floor((at + manilaOffset) / dayMs);
}

function ledgerKey(installationId: string) {
  return "sagapps.probe-budget.v1." + installationId;
}

async function loadLedger(key: string, day: number): Promise<Ledger> {
  const stored = await SecureStore.getItemAsync(key);
  if (stored == null) return { day, used: 0, automatic: 0, lastAutomaticAt: null };
  const ledger: Ledger = JSON.parse(stored);
  if (!Number.isSafeInteger(ledger.day) || !Number.isSafeInteger(ledger.used) ||
      ledger.used < 0 || ledger.used > dailyLimit || !Number.isSafeInteger(ledger.automatic) ||
      ledger.automatic < 0 || ledger.automatic > automaticLimit ||
      (ledger.lastAutomaticAt !== null && !Number.isSafeInteger(ledger.lastAutomaticAt))) {
    throw new Error("Invalid probe budget");
  }
  if (day > ledger.day) return { ...ledger, day, used: 0, automatic: 0 };
  return ledger;
}

function nextAutomatic(ledger: Ledger): number | null {
  const spacing = ledger.lastAutomaticAt === null ? 0 : ledger.lastAutomaticAt + automaticSpacing;
  const reset = ledger.automatic >= automaticLimit ? (ledger.day + 1) * dayMs - manilaOffset : 0;
  return Math.max(spacing, reset) || null;
}

export function probeAllowance(installationId: string) {
  return serialize(async () => {
    const now = Date.now();
    const day = manilaDay(now);
    const ledger = await loadLedger(ledgerKey(installationId), day);
    const remainingBytes = day < ledger.day ? 0 : dailyLimit - ledger.used;
    const automaticRemaining = day < ledger.day ? 0 : automaticLimit - ledger.automatic;
    const nextAutomaticAt = nextAutomatic(ledger);
    return { remainingBytes, automaticRemaining, nextAutomaticAt };
  });
}

export function reserveProbe(bytes: number, automatic: boolean, installationId: string) {
  return serialize(async () => {
    if (!Number.isSafeInteger(bytes) || bytes <= 0 || bytes > dailyLimit) return null;
    const key = ledgerKey(installationId);
    const now = Date.now();
    const day = manilaDay(now);
    const ledger = await loadLedger(key, day);
    if (day < ledger.day || ledger.used + bytes > dailyLimit ||
        (automatic && (nextAutomatic(ledger) ?? 0) > now)) return null;

    ledger.used += bytes;
    if (automatic) {
      ledger.automatic++;
      ledger.lastAutomaticAt = now;
    }
    await SecureStore.setItemAsync(key, JSON.stringify(ledger));

    let settled = false;
    return {
      settle(actual: number): Promise<void> {
        if (!Number.isSafeInteger(actual) || actual < 0 || actual > bytes) {
          return Promise.reject(new Error("Invalid probe byte count"));
        }
        return serialize(async () => {
          if (settled) return;
          settled = true;
          const current = await loadLedger(key, day);
          if (current.day === day) {
            current.used -= bytes - actual;
            await SecureStore.setItemAsync(key, JSON.stringify(current));
          }
        });
      },
    };
  });
}
