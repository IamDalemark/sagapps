import * as Location from "expo-location";
import { diagnoseRadio, powerAllowed, type RadioDiagnostic } from "../../../modules/radio";
import { canCapture } from "../identity/collection";
import { capture, resetCaptureEvidence, type CaptureOptions } from "./capture";
import { OfflineTracker } from "./offline";

jest.mock("../identity/collection", () => ({ canCapture: jest.fn() }));
jest.mock("../../../modules/radio", () => ({
  powerAllowed: jest.fn(), diagnoseRadio: jest.fn(), requestId: () => "reading",
}));
jest.mock("expo-location", () => ({
  Accuracy: { High: 4 }, getForegroundPermissionsAsync: jest.fn(), getCurrentPositionAsync: jest.fn(),
}));

const cell = "886875202bfffff";
const options: CaptureOptions = {
  member: { id: "member", enrolled: true, consent: { manual: true, background: true, probes: false, revision: 4 } },
  installationId: "installed", automatic: true, context: "indoor", allowedCells: [cell],
  carrierAliases: { globe: "Globe" }, signal: new AbortController().signal,
};
const offline: RadioDiagnostic = {
  state: "out_of_service", route: "none", routeToken: "route-1", simReady: true,
  operator: null, homeOperator: "Globe", radio: "unknown",
};
const diagnose = jest.mocked(diagnoseRadio);
const location = jest.mocked(Location.getCurrentPositionAsync);

beforeEach(() => {
  jest.useFakeTimers();
  resetCaptureEvidence(options.installationId);
  jest.mocked(canCapture).mockResolvedValue(true);
  jest.mocked(powerAllowed).mockResolvedValue(true);
  jest.mocked(Location.getForegroundPermissionsAsync).mockResolvedValue(
    { granted: true, android: { accuracy: "fine" } } as Location.LocationPermissionResponse,
  );
  location.mockImplementation(async () => ({
    coords: { latitude: 10.72, longitude: 122.54, accuracy: 50 }, timestamp: Date.now(),
  }) as Location.LocationObject);
  diagnose.mockResolvedValue(offline);
});
afterEach(() => jest.useRealTimers());

async function outage() {
  const sample = await capture(options);
  return sample.kind === "sample" ? sample.outage : null;
}

it("requires distinct observations at least 30 seconds apart and produces one candidate", async () => {
  expect(await capture(options)).toEqual({ kind: "skipped", reason: "waiting_for_outage" });
  jest.advanceTimersByTime(29_999);
  expect(await outage()).toBeNull();
  jest.advanceTimersByTime(1001);
  expect(await outage()).toMatchObject({
    outcome: "no_service", carrier: "Globe", cell, context: "unknown",
    outage_seconds: 31, download_kbps: null, upload_kbps: null, latency_ms: null, probe_id: null,
  });
  expect(await outage()).toBeNull();
});

it.each([
  { state: "airplane_mode" }, { state: "data_disabled" }, { state: "unavailable" },
  { state: "roaming" }, { route: "wifi" }, { route: "vpn" }, { route: "unknown" },
  { homeOperator: null }, { operator: "unrecognized" }, { simReady: false }, { routeToken: "route-2" },
] satisfies Partial<RadioDiagnostic>[])("breaks an outage sequence on %j", async fields => {
  expect(await outage()).toBeNull();
  jest.advanceTimersByTime(30_000);
  diagnose.mockResolvedValueOnce({ ...offline, ...fields });
  expect(await outage()).toBeNull();
  diagnose.mockResolvedValue(offline);
  jest.advanceTimersByTime(30_000);
  expect(await outage()).toBeNull();
});

it("clears prior evidence after a failed fix", async () => {
  expect(await outage()).toBeNull();
  jest.advanceTimersByTime(30_000);
  location.mockRejectedValueOnce(new Error("provider timed out"));
  expect(await outage()).toBeNull();
  jest.advanceTimersByTime(30_000);
  expect(await outage()).toBeNull();
});

it("does not pair observations across a changed area, grant, or installation", () => {
  const tracker = new OfflineTracker();
  const point = { cell, carrier: "Globe", routeToken: "route-1", revision: 1, atMs: 0 } as const;
  expect(tracker.observe("a", point)).toBeNull();
  expect(tracker.observe("b", { ...point, atMs: 30_000 })).toBeNull();
  expect(tracker.observe("a", { ...point, cell: "other", atMs: 30_000 })).toBeNull();
  expect(tracker.observe("a", { ...point, cell: "other", revision: 2, atMs: 60_000 })).toBeNull();
});
