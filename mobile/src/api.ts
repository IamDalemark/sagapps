export function publicConfig(
  url: string | undefined,
  publicToken: string | undefined,
) {
  if (!url || !publicToken || !/^pk\.[\w-]+\.[\w-]+$/.test(publicToken)) return null;
  const match = /^https:\/\/([\w.-]+)(?::(\d{1,5}))?\/?$/.exec(url);
  if (!match || (match[2] && (+match[2] < 1 || +match[2] > 65535))) return null;
  return { origin: url.replace(/\/$/, ""), publicToken };
}

export async function checkService(origin: string, signal: AbortSignal): Promise<boolean> {
  try {
    const response = await fetch(origin + "/v1/health", { credentials: "omit", signal });
    return response.ok && (await response.json())?.status === "ok";
  } catch {
    return false;
  }
}
