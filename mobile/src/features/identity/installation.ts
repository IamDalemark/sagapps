import * as SecureStore from "expo-secure-store";
import { installationPublicKey, requestId, signCanonical } from "../../../modules/radio";
import { apiOrigin } from "../../api";
import { observationDigest } from "../../boundaries";
import { memberRequest } from "./member";

const KEY = "sagapps.installation.v1";
const pending = new Map<string, Promise<string>>();

async function register(account: string, token: string): Promise<string> {
  const origin = apiOrigin();
  if (!origin || !account) throw new Error("Missing installation scope");
  const publicKey = await installationPublicKey();
  if (!/^0[23][0-9a-f]{64}$/.test(publicKey)) throw new Error("Invalid signing key");
  const stored = await SecureStore.getItemAsync(KEY);
  const cached = stored ? JSON.parse(stored) : null;
  const matches = cached?.origin === origin && cached.account === account && cached.publicKey === publicKey;
  if (matches && typeof cached.id === "string" && cached.id) return cached.id;
  // Keep the same idempotency key across network failures and process restarts.
  const entry = { account, origin, publicKey, request: matches ? cached.request : requestId() };
  await SecureStore.setItemAsync(KEY, JSON.stringify(entry));
  const result = await memberRequest(token, "POST", "/installations", { public_key: publicKey }, entry.request);
  const id = result?.installation_id;
  if (typeof id !== "string" || !id) throw new Error("Invalid installation response");
  await SecureStore.setItemAsync(KEY, JSON.stringify({ ...entry, id }));
  return id;
}

export function ensureInstallation(account: string, token: string) {
  const active = pending.get(account);
  if (active) return active;
  const registration = register(account, token).finally(() => pending.delete(account));
  pending.set(account, registration);
  return registration;
}

export async function signObservation(payload: Record<string, unknown>) {
  return signCanonical(observationDigest(payload).canonical);
}
