import { apiOrigin, AuthError } from "../../api";

export type Selection = { sku: "area-week" | "area-pass"; area: string; week: string };
export type Quote = Selection & {
  id: string;
  centavos: number;
  expires_at: string;
  duration_days: number;
  policy_version: string;
};
export type Attempt =
  | { kind: "quote"; selection: Selection; key: string }
  | { kind: "confirmation" | "cancellation"; quote: Quote; key: string };

const uuid = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/;

export async function submit(token: string | null, attempt: Attempt, controller: AbortController): Promise<Quote> {
  if (!token) throw new AuthError(401);
  const origin = apiOrigin();
  if (!origin) throw new AuthError(0);
  const timer = setTimeout(() => controller.abort(), 15_000);
  try {
    const selection = attempt.kind === "quote" ? attempt.selection : attempt.quote;
    const suffix = attempt.kind === "quote" ? "" : "/" + attempt.quote.id + "/simulate";
    const response = await fetch(origin + "/v1/orders" + suffix, {
      method: "POST",
      headers: {
        Authorization: "Bearer " + token,
        "Content-Type": "application/json",
        "Idempotency-Key": attempt.key,
      },
      body: JSON.stringify(attempt.kind === "quote" ? selection : {
        result: attempt.kind === "confirmation" ? "success" : "failure",
      }),
      credentials: "omit",
      redirect: "error",
      signal: controller.signal,
    });
    if (response.status !== 200) throw new AuthError(response.status);
    const data = await response.json();
    const expected = { quote: "pending", confirmation: "confirmed", cancellation: "failed" };
    if (data?.simulated !== true || data.status !== expected[attempt.kind] ||
        !uuid.test(data.id) || data.area !== selection.area || data.week !== selection.week ||
        data.sku !== selection.sku || !Number.isSafeInteger(data.centavos) || data.centavos <= 0 ||
        !Number.isFinite(Date.parse(data.expires_at)) || data.duration_days !== 30 ||
        typeof data.policy_version !== "string" || !data.policy_version ||
        (attempt.kind === "confirmation" ? !uuid.test(data.entitlement_id) : data.entitlement_id !== null)) {
      throw new AuthError(0);
    }
    if (attempt.kind !== "quote" && (data.id !== attempt.quote.id ||
        data.centavos !== attempt.quote.centavos || data.policy_version !== attempt.quote.policy_version ||
        data.expires_at !== attempt.quote.expires_at)) throw new AuthError(0);
    return data;
  } finally {
    clearTimeout(timer);
  }
}
