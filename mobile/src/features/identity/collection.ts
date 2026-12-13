import { sha256 } from "@noble/hashes/sha2";
import { bytesToHex } from "@noble/hashes/utils";
import * as SecureStore from "expo-secure-store";
import { apiOrigin } from "../../api";
import { ensureInstallation } from "./installation";
import { memberRequest } from "./member";
import { readMaskedWallet } from "./walletProtocol";

export const policy = "pilot-v1";
export const off = { manual: false, background: false, probes: false };
export type Consent = typeof off & { revision: number };
export type Member = { id: string; enrolled: boolean; consent: Consent; maskedWallet?: string | null };
type Collection = { stop(): void; discard(): Promise<void> | void };

const workers = new Set<Collection>();
const memberListeners = new Set<(member: Member) => void>();
let generation = 0;
const blocked = new Set<string>();

// Capture and queued upload workers attach here when created.
export function bindCollection(worker: Collection) {
  workers.add(worker);
  return () => { workers.delete(worker); };
}

export function subscribeMember(listener: (member: Member) => void) {
  memberListeners.add(listener);
  return () => { memberListeners.delete(listener); };
}

function publishMember(member: Member) {
  for (const listener of memberListeners) listener(member);
  return member;
}

export async function pauseAndDiscard() {
  generation++;
  await Promise.all(Array.from(workers, async worker => {
    try { worker.stop(); } finally { await worker.discard(); }
  }));
}

function pendingKey(id: string) {
  return "sagapps.withdraw." + bytesToHex(sha256(JSON.stringify([apiOrigin(), id])));
}

function parseConsent(value: Consent): Consent {
  if (!Number.isSafeInteger(value?.revision) || value.revision < 0 ||
      typeof value.manual !== "boolean" || typeof value.background !== "boolean" ||
      typeof value.probes !== "boolean" || (!value.manual && value.background) || (value.probes && !value.background)) {
    throw new Error("Invalid consent");
  }
  return value;
}

async function update(token: string, choices: Consent) {
  const { manual, background, probes, revision } = choices;
  const saved = parseConsent(await memberRequest(token, "PUT", "/consents", {
    manual, background, probes, revision, policy_version: policy,
  }));
  if (saved.revision <= revision || saved.manual !== manual ||
      saved.background !== background || saved.probes !== probes) {
    throw new Error("Consent was not confirmed");
  }
  return saved;
}

export async function loadMember(token: string, expectedId?: string): Promise<Member> {
  const profile = await memberRequest(token, "GET", "");
  if (typeof profile?.id !== "string" || !profile.id || typeof profile.enrolled !== "boolean" ||
      (expectedId && expectedId !== profile.id)) throw new Error("Account changed");
  const { id, enrolled } = profile;
  let consent = parseConsent(profile.consent);
  const key = pendingKey(id);
  if (blocked.has(key) || await SecureStore.getItemAsync(key)) {
    await pauseAndDiscard();
    if (consent.manual) consent = await update(token, { ...off, revision: consent.revision });
    await SecureStore.deleteItemAsync(key);
    blocked.delete(key);
  }
  // Keep private account fields out of UI state.
  const maskedWallet = readMaskedWallet(profile.wallet);
  return publishMember({ id, enrolled, consent, ...(maskedWallet !== undefined ? { maskedWallet } : {}) });
}

export async function withdraw(id: string, accessToken: () => Promise<string | null>) {
  const key = pendingKey(id);
  blocked.add(key);
  await Promise.all([pauseAndDiscard(), SecureStore.setItemAsync(key, "pending")]);
  const token = await accessToken();
  if (!token) throw new Error("Sign in to sync withdrawal");
  return loadMember(token, id);
}

export async function saveConsent(member: Member, choices: typeof off, token: string) {
  const key = pendingKey(member.id);
  const version = generation;
  if (!member.enrolled || !choices.manual || blocked.has(key) || await SecureStore.getItemAsync(key)) {
    throw new Error("Collection unavailable");
  }
  if (choices.probes && !choices.background) throw new Error("Background consent required");
  await ensureInstallation(member.id, token);
  if (version !== generation) throw new Error("Collection paused");
  const consent = await update(token, { ...choices, revision: member.consent.revision });
  return publishMember({ ...member, consent });
}

export async function beforeUpload(id: string, revision: number, token: string) {
  const version = generation;
  try {
    const member = await loadMember(token, id);
    return version === generation && member.enrolled && member.consent.manual &&
      member.consent.revision === revision && !blocked.has(pendingKey(id));
  } catch {
    return false;
  }
}

export async function deleteMember(id: string, token: string) {
  await pauseAndDiscard();
  await memberRequest(token, "DELETE", "", { confirm: true });
  blocked.delete(pendingKey(id));
  await SecureStore.deleteItemAsync(pendingKey(id)).catch(() => undefined);
}

// An offline capture may use an already loaded grant. Upload always checks the server.
export async function canCapture(member: Member, automatic: boolean) {
  const key = pendingKey(member.id);
  const version = generation;
  return member.enrolled && member.consent.manual && member.consent.revision > 0 &&
    (!automatic || member.consent.background) && !blocked.has(key) &&
    !(await SecureStore.getItemAsync(key)) && version === generation;
}
