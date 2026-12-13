import * as Location from "expo-location";
import * as SecureStore from "expo-secure-store";
import * as TaskManager from "expo-task-manager";
import { AppState, PermissionsAndroid, Platform } from "react-native";
import { collectionNoticeActive } from "../../../modules/radio";
import { apiOrigin } from "../../api";
import { bindCollection, canCapture, loadMember, subscribeMember, type Member } from "../identity/collection";
import { ensureInstallation } from "../identity/installation";
import {
  automaticInterval, backgroundRunning, backgroundStatus, collectionTask,
  reconcileBackgroundCollection,
  startBackgroundCollection, stopBackgroundCollection,
} from "./background";
import { captureReading, type ReadingPayload } from "./capture";
import { enqueue } from "./queue";

jest.mock("expo-location", () => ({
  Accuracy: { High: 4 },
  requestForegroundPermissionsAsync: jest.fn(), getForegroundPermissionsAsync: jest.fn(),
  hasStartedLocationUpdatesAsync: jest.fn(), startLocationUpdatesAsync: jest.fn(), stopLocationUpdatesAsync: jest.fn(),
}));
jest.mock("expo-secure-store", () => ({
  getItemAsync: jest.fn(), setItemAsync: jest.fn(),
}));
jest.mock("expo-task-manager", () => ({ defineTask: jest.fn(), isAvailableAsync: jest.fn() }));
jest.mock("../../../modules/radio", () => ({ collectionNoticeActive: jest.fn() }));
jest.mock("../../api", () => ({ apiOrigin: jest.fn() }));
jest.mock("../identity/collection", () => ({
  bindCollection: jest.fn(), canCapture: jest.fn(), loadMember: jest.fn(), subscribeMember: jest.fn(),
}));
jest.mock("../identity/installation", () => ({ ensureInstallation: jest.fn() }));
jest.mock("./capture", () => ({ captureReading: jest.fn(), resetCaptureEvidence: jest.fn() }));
jest.mock("./queue", () => ({ enqueue: jest.fn() }));

const grant = { granted: true, android: { accuracy: "fine" } } as Location.LocationPermissionResponse;
const member: Member = {
  id: "member", enrolled: true, consent: { manual: true, background: true, probes: false, revision: 4 },
};
const scope = { origin: "https://pilot.example", account: "member" };
const token = jest.fn(async () => "token");
const start = jest.mocked(Location.startLocationUpdatesAsync);
const stop = jest.mocked(Location.stopLocationUpdatesAsync);
const capture = jest.mocked(captureReading);
const queue = jest.mocked(enqueue);
const [, execute] = jest.mocked(TaskManager.defineTask).mock.calls[0]!;
const [worker] = jest.mocked(bindCollection).mock.calls[0]!;
const [onMember] = jest.mocked(subscribeMember).mock.calls[0]!;
const values = new Map<string, string>();
const reading = { captured_at: "2026-12-13T06:18:00.000Z" } as ReadingPayload;
let registered = false;

function update(offset = 0) {
  const locations = [{
    timestamp: Date.now() + offset, coords: { latitude: 10.72, longitude: 122.54, accuracy: 40 },
  } as Location.LocationObject];
  return { data: { locations }, error: null, executionInfo: { eventId: "location", taskName: collectionTask } };
}

beforeEach(() => {
  jest.useFakeTimers();
  jest.setSystemTime(new Date(reading.captured_at));
  AppState.currentState = "active";
  jest.replaceProperty(Platform, "OS", "android");
  jest.spyOn(Platform, "Version", "get").mockReturnValue(35);
  jest.spyOn(PermissionsAndroid, "request").mockResolvedValue(PermissionsAndroid.RESULTS.GRANTED);
  jest.spyOn(PermissionsAndroid, "check").mockResolvedValue(true);
  jest.mocked(apiOrigin).mockReturnValue(scope.origin);
  jest.mocked(ensureInstallation).mockResolvedValue("installation");
  jest.mocked(canCapture).mockResolvedValue(true);
  jest.mocked(loadMember).mockImplementation(async () => { onMember(member); return member; });
  jest.mocked(TaskManager.isAvailableAsync).mockResolvedValue(true);
  jest.mocked(collectionNoticeActive).mockImplementation(async () => registered);
  jest.mocked(Location.requestForegroundPermissionsAsync).mockResolvedValue(grant);
  jest.mocked(Location.getForegroundPermissionsAsync).mockResolvedValue(grant);
  jest.mocked(Location.hasStartedLocationUpdatesAsync).mockImplementation(async () => registered);
  start.mockImplementation(async () => { registered = true; });
  stop.mockImplementation(async () => { registered = false; });
  jest.mocked(SecureStore.getItemAsync).mockImplementation(async key => values.get(key) ?? null);
  jest.mocked(SecureStore.setItemAsync).mockImplementation(async (key, value) => { values.set(key, value); });
  capture.mockResolvedValue({ kind: "reading", payload: reading });
  queue.mockResolvedValue(true);
  token.mockResolvedValue("token");
});
afterEach(async () => {
  await stopBackgroundCollection();
  values.clear();
  jest.useRealTimers();
});

it("waits for a visible explicit start, granted consent and permissions", async () => {
  await execute(update());
  expect(start).not.toHaveBeenCalled();
  expect(capture).not.toHaveBeenCalled();
  AppState.currentState = "background";
  expect(await startBackgroundCollection(member, token)).toBe("foreground");
  AppState.currentState = "active";
  jest.mocked(canCapture).mockResolvedValueOnce(false);
  expect(await startBackgroundCollection(member, token)).toBe("consent");
  jest.mocked(Location.requestForegroundPermissionsAsync).mockResolvedValueOnce({
    ...grant, android: { accuracy: "coarse" },
  });
  expect(await startBackgroundCollection(member, token)).toBe("permission");
  jest.mocked(PermissionsAndroid.request).mockResolvedValueOnce(PermissionsAndroid.RESULTS.GRANTED)
    .mockResolvedValueOnce(PermissionsAndroid.RESULTS.DENIED);
  expect(await startBackgroundCollection(member, token)).toBe("permission");
  expect(start).not.toHaveBeenCalled();
});

it("runs as a stoppable location foreground service with separate speed-test consent", async () => {
  expect(await startBackgroundCollection(member, token)).toBe("running");
  expect(start).toHaveBeenCalledWith(collectionTask, expect.objectContaining({
    timeInterval: automaticInterval, foregroundService: expect.objectContaining({ killServiceOnDestroy: true }),
  }));
  await execute(update());
  expect(capture).toHaveBeenCalledWith(expect.objectContaining({
    automatic: true, context: "unknown", activeTest: false, fix: update().data.locations[0],
  }));
  expect(queue).toHaveBeenCalledWith(scope, reading, expect.any(AbortSignal));
  expect(token).toHaveBeenCalledTimes(1);
  expect(await backgroundStatus(member.id)).toMatchObject({ lastCapture: reading.captured_at });

  await stopBackgroundCollection();
  expect(backgroundRunning()).toBe(false);
  jest.advanceTimersByTime(automaticInterval);
  const withProbeConsent = { ...member, consent: { ...member.consent, probes: true } };
  expect(await startBackgroundCollection(withProbeConsent, token)).toBe("running");
  await execute(update());
  expect(capture.mock.lastCall?.[0]).toMatchObject({ activeTest: true });
});

it("persists skipped opportunities and enforces spacing after a fresh JavaScript launch", async () => {
  await startBackgroundCollection(member, token);
  capture.mockResolvedValueOnce({ kind: "skipped", reason: "area" });
  await execute(update());
  expect(await backgroundStatus(member.id)).toMatchObject({
    lastOpportunity: Date.now(), lastCapture: null, lastReason: "area",
  });
  jest.advanceTimersByTime(automaticInterval - 1);
  await execute(update());
  expect(capture).toHaveBeenCalledTimes(1);

  let fresh!: typeof import("./background");
  jest.isolateModules(() => { fresh = jest.requireActual("./background"); });
  const [, freshExecute] = jest.mocked(TaskManager.defineTask).mock.lastCall!;
  expect(fresh.backgroundRunning()).toBe(false);
  await freshExecute(update());
  expect(capture).toHaveBeenCalledTimes(1);
  await fresh.reconcileBackgroundCollection();
  expect(stop).toHaveBeenCalledWith(collectionTask);
  expect(await fresh.backgroundStatus(member.id)).toMatchObject({ lastReason: "area" });

  expect(await fresh.startBackgroundCollection(member, token)).toBe("running");
  await freshExecute(update());
  expect(capture).toHaveBeenCalledTimes(1);
  jest.advanceTimersByTime(1);
  await freshExecute(update());
  expect(capture).toHaveBeenCalledTimes(2);
  expect(await fresh.backgroundStatus(member.id)).toMatchObject({ lastCapture: reading.captured_at });
  await fresh.stopBackgroundCollection();
});

it("aborts immediately on withdrawal and ignores a reading that resolves after the stop", async () => {
  await startBackgroundCollection(member, token);
  let resolveCapture!: (result: Awaited<ReturnType<typeof captureReading>>) => void;
  let notifyStarted!: () => void;
  const started = new Promise<void>(resolve => { notifyStarted = resolve; });
  capture.mockImplementationOnce(() => {
    notifyStarted();
    return new Promise(resolve => { resolveCapture = resolve; });
  });
  const pending = execute(update());
  await started;
  const options = capture.mock.lastCall?.[0];
  worker.stop();
  expect(options?.signal.aborted).toBe(true);
  resolveCapture({ kind: "reading", payload: reading });
  await pending;
  await worker.discard();
  expect(queue).not.toHaveBeenCalled();
  expect(stop).toHaveBeenCalledWith(collectionTask);
  await execute(update());
  expect(capture).toHaveBeenCalledTimes(1);
});

it("stops a previously authorized service when automatic consent changes or permission is lost", async () => {
  await startBackgroundCollection(member, token);
  onMember({ ...member, consent: { ...member.consent, revision: 5 } });
  expect(backgroundRunning()).toBe(false);
  await reconcileBackgroundCollection();
  expect(stop).toHaveBeenCalledWith(collectionTask);

  await startBackgroundCollection(member, token);
  jest.mocked(PermissionsAndroid.check).mockResolvedValue(false);
  await execute(update());
  expect(backgroundRunning()).toBe(false);
  expect(capture).not.toHaveBeenCalled();
});

it("checks the server grant before an automatic probe and stops on a remote withdrawal", async () => {
  const withProbeConsent = { ...member, consent: { ...member.consent, probes: true } };
  await startBackgroundCollection(withProbeConsent, token);
  const revoked = { ...member, consent: { manual: false, background: false, probes: false, revision: 5 } };
  jest.mocked(loadMember).mockImplementationOnce(async () => { onMember(revoked); return revoked; });
  capture.mockImplementationOnce(async options => {
    expect(await options.accessToken?.()).toBeNull();
    expect(options.signal.aborted).toBe(true);
    return { kind: "skipped", reason: "cancelled" };
  });
  await execute(update());
  expect(loadMember).toHaveBeenCalledWith("token", member.id);
  expect(backgroundRunning()).toBe(false);
  expect(queue).not.toHaveBeenCalled();
});

it("clears the stale task after the foreground service notification disappears", async () => {
  expect(await startBackgroundCollection(member, token)).toBe("running");
  jest.mocked(collectionNoticeActive).mockResolvedValue(false);
  expect(registered).toBe(true);
  await reconcileBackgroundCollection();
  expect(backgroundRunning()).toBe(false);
  expect(stop).toHaveBeenCalledWith(collectionTask);
  await execute(update());
  expect(capture).not.toHaveBeenCalled();
});
