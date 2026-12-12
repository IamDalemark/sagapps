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
