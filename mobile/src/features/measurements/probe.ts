import { requestId } from "../../../modules/radio";
import { apiOrigin } from "../../api";
import { reserveProbe } from "./budget";
import type { ProbeMetrics } from "./capture";

const downloadBytes = 512 * 1024;
const uploadBytes = 128 * 1024;
const metadataBytes = 1024;
export const projectedProbeBytes = downloadBytes + uploadBytes + metadataBytes;
const deadlineMs = 15_000;

type ProbeOptions = {
  installationId: string;
  consentRevision: number;
  automatic: boolean;
  token: string;
  signal: AbortSignal;
  stableCellular(): Promise<boolean>;
};

type Failure = "budget" | "transport" | "timeout" | "cancelled" | "endpoint";
type ProbeResult = ({ kind: "measured"; bytes: number } & ProbeMetrics) |
  { kind: "inconclusive"; reason: Failure };

function kbps(bytes: number, elapsed: number) {
  if (elapsed <= 0) throw new Error("Invalid transfer duration");
  return Math.floor(bytes * 8 / elapsed);
}

async function readBody(response: Awaited<ReturnType<typeof import("expo/fetch").fetch>>, limit: number) {
  const reader = response.body?.getReader();
  if (!reader) throw new Error("Missing response body");
  const body = new Uint8Array(limit);
  let bytes = 0;
  try {
    while (true) {
      const chunk = await reader.read();
      if (chunk.done) return body.subarray(0, bytes);
      if (bytes + chunk.value.byteLength > limit) {
        void reader.cancel().catch(() => {});
        throw new Error("Probe response exceeded its limit");
      }
      body.set(chunk.value, bytes);
      bytes += chunk.value.byteLength;
    }
  } finally {
    reader.releaseLock();
  }
}

export async function runProbe(options: ProbeOptions): Promise<ProbeResult> {
  const origin = apiOrigin();
  if (!origin) return { kind: "inconclusive", reason: "endpoint" };

  const controller = new AbortController();
  let failure: Failure = "endpoint";
  let rejectInterrupted!: () => void;
  const interrupted = new Promise<never>((_, reject) => {
    rejectInterrupted = () => reject(new Error("Probe interrupted"));
  });
  function stop(reason: Failure) {
    if (controller.signal.aborted) return;
    failure = reason;
    controller.abort();
    rejectInterrupted();
  }

  const cancellation = () => stop("cancelled");
  const startedAt = performance.now();
  const timeout = setTimeout(() => stop("timeout"), deadlineMs);
  options.signal.addEventListener("abort", cancellation, { once: true });
  if (options.signal.aborted) cancellation();

  async function requireCellular() {
    if (performance.now() - startedAt >= deadlineMs) stop("timeout");
    if (!controller.signal.aborted && !await options.stableCellular()) stop("transport");
    if (performance.now() - startedAt >= deadlineMs) stop("timeout");
    if (controller.signal.aborted) throw new Error("Probe interrupted");
  }

  let checking = false;
  const monitor = setInterval(() => {
    if (checking || controller.signal.aborted) return;
    checking = true;
    void requireCellular().catch(() => stop("transport")).finally(() => { checking = false; });
  }, 250);

  async function request(
    path: string,
    status: number,
    limit: number,
    body?: string | ArrayBuffer,
  ) {
    // Load the native transport only when a probe actually uses it.
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    const { fetch }: typeof import("expo/fetch") = require("expo/fetch");
    await requireCellular();
    const headers: Record<string, string> = {
      Authorization: "Bearer " + options.token,
      "Cache-Control": "no-store",
      "Accept-Encoding": "identity",
    };
    if (body !== undefined) {
      headers["Idempotency-Key"] = requestId();
      headers["Content-Type"] = typeof body === "string" ? "application/json" : "application/octet-stream";
    }
    const start = performance.now();
    const response = await fetch(origin + "/v1/probes" + path, {
      method: body === undefined ? "GET" : "POST",
      headers, body, credentials: "omit", redirect: "error", signal: controller.signal,
    });
    if (response.status !== status) throw new Error("Probe request failed");
    const data = limit === 0 ? null : await readBody(response, limit);
    const elapsed = performance.now() - start;
    await requireCellular();
    return { data, elapsed };
  }

  async function perform(): Promise<ProbeResult> {
    await requireCellular();
    failure = "budget";
    const reservation = await reserveProbe(projectedProbeBytes, options.automatic, options.installationId);
    if (!reservation) return { kind: "inconclusive", reason: "budget" };
    failure = "endpoint";
    const setupBody = JSON.stringify({
      installation_id: options.installationId, consent_revision: options.consentRevision, automatic: options.automatic,
    });
    const overhead = new TextEncoder().encode(setupBody).byteLength;
    if (overhead > metadataBytes / 2) throw new Error("Probe request exceeded its limit");
    const setup = await request("", 200, metadataBytes - overhead, setupBody);
    const decoder = new TextDecoder();
    const { probe_id }: { probe_id: string } = JSON.parse(decoder.decode(setup.data!));
    if (typeof probe_id !== "string" || !/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(probe_id)) {
      throw new Error("Invalid probe session");
    }

    const path = "/" + probe_id;
    const pings = [];
    for (let i = 0; i < 3; i++) pings.push((await request(path + "/ping", 204, 0)).elapsed);
    pings.sort((a, b) => a - b);
    const download = await request(path + "/download", 200, downloadBytes);
    if (download.data?.byteLength !== downloadBytes) throw new Error("Incomplete download");

    const upload = await request(path + "/upload", 200, metadataBytes - overhead - setup.data!.byteLength,
      new ArrayBuffer(uploadBytes));
    if (!upload.data) throw new Error("Missing upload receipt");
    const { received_bytes } = JSON.parse(decoder.decode(upload.data));
    if (received_bytes !== uploadBytes) throw new Error("Incomplete upload");

    const bytes = overhead + setup.data!.byteLength + downloadBytes + uploadBytes + upload.data.byteLength;
    const result = {
      kind: "measured" as const, probe_id, bytes, latency_ms: Math.floor(pings[1]!),
      download_kbps: kbps(downloadBytes, download.elapsed), upload_kbps: kbps(received_bytes, upload.elapsed),
    };
    clearInterval(monitor);
    clearTimeout(timeout);
    await reservation.settle(bytes);
    return result;
  }

  try {
    return await Promise.race([interrupted, perform()]);
  } catch {
    return { kind: "inconclusive", reason: failure };
  } finally {
    clearInterval(monitor);
    clearTimeout(timeout);
    options.signal.removeEventListener("abort", cancellation);
    controller.abort();
  }
}
