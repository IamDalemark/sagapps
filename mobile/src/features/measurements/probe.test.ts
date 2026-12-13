import { reserveProbe } from "./budget";
import { runProbe } from "./probe";

jest.mock("expo/fetch", () => ({ fetch: (...args: Parameters<typeof fetch>) => globalThis.fetch(...args) }));
jest.mock("./budget", () => ({ reserveProbe: jest.fn() }));
jest.mock("../../../modules/radio", () => ({ requestId: jest.fn(() => "test-key") }));

const probe_id = "00000000-0000-4000-8000-000000000001";
const setup = JSON.stringify({ probe_id });
const receipt = JSON.stringify({ received_bytes: 131072 });
const original = process.env.EXPO_PUBLIC_API_URL;
const settle = jest.fn();
const stableCellular = jest.fn();
let controller: AbortController;

function input() {
  return { installationId: probe_id, consentRevision: 2, automatic: true, token: "test-token",
    signal: controller.signal, stableCellular };
}

beforeEach(() => {
  jest.useFakeTimers();
  process.env.EXPO_PUBLIC_API_URL = "https://pilot.example";
  controller = new AbortController();
  stableCellular.mockResolvedValue(true);
  jest.mocked(reserveProbe).mockResolvedValue({ settle });
});
afterEach(() => {
  jest.useRealTimers();
  if (original === undefined) delete process.env.EXPO_PUBLIC_API_URL;
  else process.env.EXPO_PUBLIC_API_URL = original;
});

function server(download = 524288, upload = receipt) {
  const durations = [100, 90, 18, 25, 1024, 300];
  let i = 0;
  return jest.spyOn(global, "fetch").mockImplementation(async () => {
    jest.advanceTimersByTime(durations[i++]!);
    if (i === 1) return new Response(setup);
    if (i < 5) return new Response(null, { status: 204 });
    if (i === 5) return new Response(new ArrayBuffer(download));
    return new Response(upload);
  });
}

it("uses the warm three-ping median and floors decimal kbps from complete transfers", async () => {
  const send = server();
  const measured = await runProbe(input());
  const body = JSON.stringify({ installation_id: probe_id, consent_revision: 2, automatic: true });
  const bytes = body.length + setup.length + receipt.length + 524288 + 131072;
  expect(measured).toEqual({ kind: "measured", probe_id, download_kbps: 4096,
    upload_kbps: 3495, latency_ms: 25, bytes });
  expect(reserveProbe).toHaveBeenCalledWith(656384, true, probe_id);
  expect(settle).toHaveBeenCalledWith(bytes);
  expect(stableCellular.mock.calls.length).toBeGreaterThanOrEqual(12);
  const base = "https://pilot.example/v1/probes";
  expect(send.mock.calls.map(([url]) => url)).toEqual([base,
    ...["ping", "ping", "ping", "download", "upload"].map(part => base + "/" + probe_id + "/" + part)]);
  expect(send.mock.calls[0]?.[1]?.body).toBe(body);
  for (const [, init] of send.mock.calls) {
    expect(init?.headers).toMatchObject({ Authorization: "Bearer test-token", "Cache-Control": "no-store" });
    if (init?.method === "POST") expect(init.headers).toMatchObject({ "Idempotency-Key": expect.any(String) });
  }
  expect(send.mock.calls[5]?.[1]?.body).toHaveProperty("byteLength", 131072);
});

it.each([[524287,receipt], [524288,'{"received_bytes":127}']] as const)(
  "retains the full reservation on incomplete transfers", async (download, upload) => {
    server(download, upload);
    expect(await runProbe(input())).toMatchObject({ kind: "inconclusive" });
    expect(settle).not.toHaveBeenCalled();
  },
);

it("does not transmit without a reservation", async () => {
  const send = server();
  jest.mocked(reserveProbe).mockResolvedValueOnce(null);
  expect(await runProbe(input())).toMatchObject({ kind: "inconclusive", reason: "budget" });
  expect(send).not.toHaveBeenCalled();
});

it("stops at a route change between requests", async () => {
  const send = server();
  stableCellular.mockResolvedValueOnce(true).mockResolvedValueOnce(true).mockResolvedValueOnce(false);
  expect(await runProbe(input())).toMatchObject({ kind: "inconclusive", reason: "transport" });
  expect(send).toHaveBeenCalledTimes(1);
  expect(settle).not.toHaveBeenCalled();
});

it.each(["timeout", "transport", "cancelled"])("aborts in-flight work on %s", async reason => {
  let started!: () => void;
  const pending = new Promise<void>(resolve => { started = resolve; });
  const send = jest.spyOn(global, "fetch").mockImplementation(() => {
    started();
    return new Promise<Response>(() => {});
  });
  const result = runProbe(input());
  await pending;
  if (reason === "cancelled") controller.abort();
  if (reason === "transport") stableCellular.mockResolvedValue(false);
  await jest.advanceTimersByTimeAsync(reason === "timeout" ? 15000 : 600);
  expect(await result).toMatchObject({ kind: "inconclusive", reason });
  expect(send.mock.calls[0]?.[1]?.signal?.aborted).toBe(true);
  expect(settle).not.toHaveBeenCalled();
  expect(jest.getTimerCount()).toBe(0);
});

it("does not convert an endpoint failure to no service", async () => {
  jest.spyOn(global, "fetch").mockResolvedValue(new Response(null, { status: 503 }));
  expect(await runProbe(input())).toMatchObject({ kind: "inconclusive" });
  expect(settle).not.toHaveBeenCalled();
});
