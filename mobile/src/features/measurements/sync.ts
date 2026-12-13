import { AppState } from "react-native";
import { requestId } from "../../../modules/radio";
import { apiOrigin } from "../../api";
import { bindCollection, loadMember } from "../identity/collection";
import { pending, queuedScope, resolvePending, type QueueScope, type Resolution } from "./queue";

type AccessToken = () => Promise<string | null>;
type SyncOptions = { scope: QueueScope; accessToken: AccessToken; signal: AbortSignal };
type SyncResult = "idle" | "progress" | "retry";

export async function syncBatch({ scope, accessToken, signal }: SyncOptions): Promise<SyncResult> {
  try {
    const items = await pending(scope);
    if (signal.aborted || !items.length) return "idle";
    const token = await accessToken();
    if (!token || signal.aborted) return "retry";
    const member = await loadMember(token, scope.account);
    if (signal.aborted) return "idle";

    const eligible = member.enrolled && member.consent.manual
      ? items.filter(({ envelope }) => envelope.payload.consent_revision === member.consent.revision)
      : [];
    if (eligible.length !== items.length) {
      const stale = items.filter(item => !eligible.includes(item));
      await resolvePending(scope, stale.map(item => ({
        id: item.envelope.payload.reading_id, status: "rejected",
      })));
    }
    const batch = eligible.slice(0, 20);
    if (!batch.length || signal.aborted) return "progress";
    const controller = new AbortController();
    const abort = () => controller.abort();
    signal.addEventListener("abort", abort);
    const timeout = setTimeout(abort, 15_000);
    try {
      const response = await fetch(scope.origin + "/v1/readings", {
        method: "POST", credentials: "omit", redirect: "error", signal: controller.signal,
        headers: {
          Authorization: "Bearer " + token,
          "Content-Type": "application/json",
          "Idempotency-Key": requestId(),
        },
        body: JSON.stringify({ items: batch.map(item => item.envelope) }),
      });
      if (signal.aborted || !response.ok) return "retry";
      const body: { items?: { reading_id?: string; status?: string }[] } = await response.json();
      if (signal.aborted || !Array.isArray(body?.items)) return "retry";
      const resolutions: Resolution[] = [];
      batch.forEach((item, index) => {
        const id = item.envelope.payload.reading_id;
        const disposition = body.items?.[index];
        if (!disposition || disposition.reading_id !== id) return;
        const { status } = disposition;
        if (status === "accepted" || status === "rejected" || status === "conflict") {
          resolutions.push({ id, status });
        }
      });
      if (resolutions.length) await resolvePending(scope, resolutions);
      return resolutions.length === batch.length ? "progress" : "retry";
    } finally {
      clearTimeout(timeout);
      signal.removeEventListener("abort", abort);
    }
  } catch {
    return "retry";
  }
}

const IDLE_POLL = 15_000;
const MAX_BACKOFF = 120_000;

export function startReadingSync(accessToken: AccessToken) {
  let controller: AbortController | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let disposed = false;
  let wait = 2_000;

  function stop() {
    clearTimeout(timer);
    controller?.abort();
  }

  function schedule(delay: number) {
    clearTimeout(timer);
    if (!disposed && AppState.currentState !== "background") {
      timer = setTimeout(() => { void run(); }, delay);
    }
  }

  async function run() {
    if (disposed || controller || AppState.currentState === "background") return;
    controller = new AbortController();
    let result: SyncResult = "idle";
    try {
      const origin = apiOrigin();
      const scope = origin && await queuedScope(origin);
      if (scope && !controller.signal.aborted) {
        result = await syncBatch({ scope, accessToken, signal: controller.signal });
      }
    } catch {
      result = "retry";
    } finally {
      controller = undefined;
      schedule(result === "progress" ? 0 : result === "retry" ? wait : IDLE_POLL);
      wait = result === "retry" ? Math.min(MAX_BACKOFF, wait * 2) : 2_000;
    }
  }

  const unbind = bindCollection({ stop, discard() {} });
  const subscription = AppState.addEventListener("change", state => {
    if (state === "active") {
      wait = 2_000;
      schedule(0);
    } else {
      stop();
    }
  });
  schedule(0);
  return () => {
    disposed = true;
    stop();
    unbind();
    subscription.remove();
  };
}
