import { requestId } from "../../../modules/radio";
import { apiOrigin, AuthError } from "../../api";

export async function memberRequest(
  token: string,
  method: "GET" | "POST" | "PUT" | "DELETE",
  path: "" | "/installations" | "/consents" | "/wallet" | "/wallet/challenge" | "/wallet/confirm",
  body?: object,
  idempotencyKey?: string,
) {
  const origin = apiOrigin();
  if (!origin || !token) throw new AuthError(0);
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 15000);
  try {
    const response = await fetch(origin + "/v1/me" + path, {
      method,
      headers: {
        Authorization: "Bearer " + token,
        ...(method === "GET" ? {} : {
          "Content-Type": "application/json",
          "Idempotency-Key": idempotencyKey ?? requestId(),
        }),
      },
      body: body ? JSON.stringify(body) : undefined,
      credentials: "omit",
      redirect: "error",
      signal: controller.signal,
    });
    // Account erasure returns no body. Wallet changes return the committed version.
    const empty = method === "DELETE" && path === "";
    if (response.status !== (empty ? 204 : 200)) throw new AuthError(response.status);
    if (!empty) return await response.json();
  } finally {
    clearTimeout(timeout);
  }
}
