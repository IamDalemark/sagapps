export function publicConfig(
  url: string | undefined,
  publicToken: string | undefined,
) {
  const origin = apiOrigin(url);
  if (!origin || !publicToken || !/^pk\.[\w-]+\.[\w-]+$/.test(publicToken)) return null;
  return { origin, publicToken };
}

export function apiOrigin(url = process.env.EXPO_PUBLIC_API_URL) {
  if (!url) return null;
  const match = /^https:\/\/([\w.-]+)(?::(\d{1,5}))?\/?$/.exec(url);
  if (!match || (match[2] && (+match[2] < 1 || +match[2] > 65535))) return null;
  return url.replace(/\/$/, "");
}

export async function checkService(origin: string, signal: AbortSignal): Promise<boolean> {
  try {
    const response = await fetch(origin + "/v1/health", { credentials: "omit", signal });
    return response.ok && (await response.json())?.status === "ok";
  } catch {
    return false;
  }
}

export type AuthAction = "register" | "verify" | "login" | "refresh" | "logout";

export class AuthError extends Error {
  constructor(readonly status: number) {
    super("Account request failed");
  }
}

export async function authRequest(action: AuthAction, body: Record<string, string>) {
  const origin = apiOrigin();
  if (!origin) throw new AuthError(0);
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 15000);
  try {
    const response = await fetch(origin + "/v1/auth/" + action, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      credentials: "omit",
      redirect: "error",
      signal: controller.signal,
      body: JSON.stringify(body),
    });
    const expected = { register: 202, verify: 204, login: 200, refresh: 200, logout: 204 };
    if (response.status !== expected[action]) throw new AuthError(response.status);
    if (action !== "login" && action !== "refresh") return;
    const pair = await response.json();
    if (typeof pair?.access_token !== "string" || !pair.access_token ||
        typeof pair?.refresh_token !== "string" || !pair.refresh_token) throw new AuthError(0);
    return { access: String(pair.access_token), refresh: String(pair.refresh_token) };
  } finally {
    clearTimeout(timeout);
  }
}

export type MapMetric = "service" | "download" | "upload" | "latency" | "lte_rsrp" | "nr_ss_rsrp";
export type MapFilters = {
  area: string;
  carrier: string;
  week: string;
  band?: string;
  context?: string;
  metric: MapMetric;
};
export type MapRelease = { id: string; week: string; generated_at: string };
export type MapArea = { area: string; label: string; center: [number, number]; cells: string[] };
export type MapCatalog = {
  areas: MapArea[];
  carriers: string[];
  latest_week: string | null;
  releases: MapRelease[];
};
export type MapCell = {
  cell: string;
  selected: {
    value: number | null;
    count: number | null;
    unit: string;
    evidence: "insufficient_data" | "limited_evidence" | "sufficient_evidence";
    status: "observed_dead_zone" | "intermittent" | "mostly_available" | null;
  };
};
export type MapSnapshot = {
  cells: MapCell[];
  week: string;
  unit: string;
  method: string;
  limitations: string[];
  release: MapRelease;
};

async function publicMapRequest<T>(path: string, signal: AbortSignal): Promise<T> {
  const origin = apiOrigin();
  if (!origin) throw new Error("Coverage service settings are missing.");
  const response = await fetch(origin + "/v1/map/" + path, { credentials: "omit", signal });
  if (!response.ok) throw new Error("Coverage data could not be loaded.");
  return response.json();
}

export function mapCatalog(signal: AbortSignal) {
  return publicMapRequest<MapCatalog>("areas", signal);
}

export function mapCells(filters: MapFilters, signal: AbortSignal) {
  const query = new URLSearchParams();
  for (const [key, value] of Object.entries(filters)) {
    if (value !== undefined) query.set(key, value);
  }
  return publicMapRequest<MapSnapshot>("cells?" + query.toString(), signal);
}

export type PublicOffer = {
  id: string;
  cell: string;
  area: string;
  carrier: string;
  policy_version: string;
  bonus_sgp: string;
  base_sgp: string;
  eligible_modalities: string[];
  starts_at: string;
  ends_at: string;
  terms: string;
};

export type PersonalOfferEligibility = {
  offer_id: string;
  eligible_for_bonus: boolean;
  eligibility: "bonus_eligible" | "base_only" | "already_matched" | "closed";
  in_roster: boolean;
  already_matched: boolean;
  matched_reading_id: string | null;
  bonus_sgp: string;
  offer_bonus_sgp: string;
  base_sgp: string;
  policy_version: string;
  reason: string;
};

export async function publicOffers(area: string, signal: AbortSignal, carrier?: string): Promise<PublicOffer[]> {
  const origin = apiOrigin();
  if (!origin) throw new Error("Bounty service settings are missing.");
  const query = new URLSearchParams({ area });
  if (carrier) query.set("carrier", carrier);
  const response = await fetch(`${origin}/v1/bounties?${query.toString()}`, { credentials: "omit", signal });
  if (!response.ok) throw new Error("Sampling offers could not be loaded.");
  const data = await response.json();
  return Array.isArray(data?.items) ? (data.items as PublicOffer[]) : [];
}

export async function personalOfferEligibility(
  offerId: string,
  token: string,
  signal: AbortSignal,
): Promise<PersonalOfferEligibility> {
  const origin = apiOrigin();
  if (!origin) throw new Error("Bounty service settings are missing.");
  const response = await fetch(`${origin}/v1/me/bounties/${encodeURIComponent(offerId)}`, {
    headers: { Authorization: `Bearer ${token}` },
    credentials: "omit",
    signal,
  });
  if (!response.ok) throw new Error("Personal eligibility could not be loaded.");
  return response.json();
}
