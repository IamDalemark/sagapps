import { fireEvent, render, screen } from "@testing-library/react-native";
import * as Location from "expo-location";
import { PermissionsAndroid } from "react-native";
import History from "../../app/history";
import Measure from "../../app/measure";
import { useMeasurementAccess } from "./access";
import { probeAllowance } from "./budget";
import { captureReading, type ReadingPayload } from "./capture";
import { enqueue, pending, queueSummary } from "./queue";

jest.mock("expo-router", () => ({
  Link: jest.requireActual("react-native").Text,
  useFocusEffect: (effect: () => void | (() => void)) =>
    jest.requireActual("react").useEffect(effect, [effect]),
}));
jest.mock("expo-location", () => ({ requestForegroundPermissionsAsync: jest.fn() }));
jest.mock("../identity/collection", () => ({ bindCollection: () => () => {}, canCapture: async () => true }));
jest.mock("./access");
jest.mock("./budget");
jest.mock("./capture");
jest.mock("./probe", () => ({ projectedProbeBytes: 656384 }));
jest.mock("./queue");

const scope = { origin: "https://pilot.example", account: "contributor" };
const member = {
  id: scope.account, enrolled: true, consent: { manual: true, revision: 1, background: false, probes: false },
};
const access = { scope, member, installationId: "installation" };
const accessToken = jest.fn(async () => "token");
const reading = {
  reading_id: "local", captured_at: "2026-12-13T10:00:00Z", carrier: "Globe",
  radio: "LTE", outcome: "signal_only",
} as ReadingPayload;

beforeEach(() => {
  jest.mocked(useMeasurementAccess).mockReturnValue({ access, signedIn: true, accessToken, failed: false, reload: jest.fn() });
  jest.mocked(probeAllowance).mockResolvedValue({ remainingBytes: 1024 * 1024, automaticRemaining: 4, nextAutomaticAt: null });
  jest.mocked(Location.requestForegroundPermissionsAsync).mockResolvedValue({
    granted: true, android: { accuracy: "fine" },
  } as Location.LocationPermissionResponse);
  jest.spyOn(PermissionsAndroid, "request").mockResolvedValue(PermissionsAndroid.RESULTS.GRANTED);
});

it("shows the data allowance and queues a passive reading with the selected context", async () => {
  jest.mocked(captureReading).mockResolvedValue({ kind: "reading", payload: reading });
  jest.mocked(enqueue).mockResolvedValue(true);
  render(<Measure />);
  expect(await screen.findByText("1.00 MiB left today")).toBeVisible();
  expect(screen.getByText(/641 KiB/)).toBeVisible();
  fireEvent.press(screen.getByRole("radio", { name: "Outdoors" }));
  fireEvent.press(screen.getByRole("button", { name: "Check signal" }));
  expect(await screen.findByText(/Signal reading saved. Queued for sync/)).toBeVisible();
  expect(captureReading).toHaveBeenCalledWith(expect.objectContaining({
    context: "outdoor", automatic: false, activeTest: false,
  }));
  expect(accessToken).not.toHaveBeenCalled();
  expect(enqueue).toHaveBeenCalledWith(scope, reading, expect.any(AbortSignal));
});

it("guides a second offline check without storing a reading after the first", async () => {
  jest.mocked(captureReading).mockResolvedValue({ kind: "skipped", reason: "waiting_for_outage" });
  render(<Measure />);
  fireEvent.press(screen.getByRole("button", { name: "Check signal" }));
  expect(await screen.findByText(/Check again in at least 30 seconds/)).toBeVisible();
  expect(enqueue).not.toHaveBeenCalled();
});

it("separates the phone queue and discarded count from accepted service readings", async () => {
  jest.mocked(queueSummary).mockResolvedValue({ queued: 1, expired: 2, discarded: 3 });
  jest.mocked(pending).mockResolvedValue([{ digest: "private", envelope: { payload: reading, signature: "secret" } }]);
  const request = jest.spyOn(global, "fetch").mockImplementation(async url => {
    if (String(url).endsWith("/me/earnings")) return new Response(null, { status: 503 });
    return new Response(JSON.stringify({
      items: [{ ...reading, reading_id: "remote", carrier: "Smart", radio: "NR", outcome: "measured" }],
      next_cursor: null,
    }));
  });
  render(<History />);
  expect(await screen.findByText("1 queued · 2 expired · 3 discarded")).toBeVisible();
  expect(screen.getByText("Signal reading · Globe LTE")).toBeVisible();
  expect(await screen.findByText("Speed test · Smart NR")).toBeVisible();
  expect(await screen.findByText("Retry earnings")).toBeVisible();
  expect(screen.queryByText("secret")).toBeNull();
  expect(request).toHaveBeenCalledWith(scope.origin + "/v1/me/readings?limit=25", expect.objectContaining({
    headers: { Authorization: "Bearer token" },
  }));
});
