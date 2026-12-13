import { sha256 } from "@noble/hashes/sha2";
import { bytesToHex } from "@noble/hashes/utils";
import * as Location from "expo-location";
import * as SecureStore from "expo-secure-store";
import * as TaskManager from "expo-task-manager";
import { AppState, PermissionsAndroid, Platform } from "react-native";
import { collectionNoticeActive } from "../../../modules/radio";
import { apiOrigin } from "../../api";
import { bindCollection, canCapture, loadMember, subscribeMember, type Member } from "../identity/collection";
import { ensureInstallation } from "../identity/installation";
import { captureReading, resetCaptureEvidence } from "./capture";
import { allowedCells, carrierAliases } from "./policy";
import { enqueue, type QueueScope } from "./queue";

export const automaticInterval = 30 * 60_000;
export const collectionTask = "sagapps-background-measurement";
type AccessToken = () => Promise<string | null>;
type Collection = {
  member: Member;
  installationId: string;
  scope: QueueScope;
  accessToken: AccessToken;
  controller: AbortController;
  processing: boolean;
  ready: Promise<boolean>;
};
type Status = { lastOpportunity: number | null; lastCapture: string | null; lastReason: string | null };
type StartResult = "running" | "consent" | "permission" | "foreground" | "unavailable" | "cancelled";
const emptyStatus: Status = { lastOpportunity: null, lastCapture: null, lastReason: null };
const listeners = new Set<() => void>();
let active: Collection | null = null;
let starting: Member | null = null;
let generation = 0;
let serviceWork: Promise<unknown> = Promise.resolve();

function control<T>(run: () => Promise<T>): Promise<T> {
  const next = serviceWork.then(run, run);
  serviceWork = next;
  return next;
}

function changed() {
  for (const listener of listeners) listener();
}

export function subscribeBackground(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function backgroundRunning() {
  return active !== null;
}

function statusKey(scope: QueueScope) {
  return "sagapps.background.v1." + bytesToHex(sha256(JSON.stringify([scope.origin, scope.account])));
}

async function readStatus(scope: QueueScope): Promise<Status> {
  const stored = await SecureStore.getItemAsync(statusKey(scope));
  const status: Status = stored ? JSON.parse(stored) : emptyStatus;
  if (status.lastOpportunity !== null && !Number.isSafeInteger(status.lastOpportunity)) {
    throw new Error("Invalid background capture timing");
  }
  return status;
}

export async function backgroundStatus(account: string): Promise<Status> {
  const origin = apiOrigin();
  return origin ? readStatus({ origin, account }) : emptyStatus;
}

async function saveStatus(scope: QueueScope, status: Status) {
  await SecureStore.setItemAsync(statusKey(scope), JSON.stringify(status));
  changed();
}

const phonePermission = PermissionsAndroid.PERMISSIONS.READ_PHONE_STATE;
const notificationPermission = PermissionsAndroid.PERMISSIONS.POST_NOTIFICATIONS;

function needsNotificationPermission() {
  return Platform.OS === "android" && Number(Platform.Version) >= 33;
}

async function requestPermissions() {
  const foreground = await Location.requestForegroundPermissionsAsync();
  if (!foreground.granted || foreground.android?.accuracy !== "fine") return false;
  if (await PermissionsAndroid.request(phonePermission) !== PermissionsAndroid.RESULTS.GRANTED) return false;
  return !needsNotificationPermission() ||
    await PermissionsAndroid.request(notificationPermission) === PermissionsAndroid.RESULTS.GRANTED;
}

async function stillPermitted() {
  const [foreground, phone, notice, service] = await Promise.all([
    Location.getForegroundPermissionsAsync(),
    PermissionsAndroid.check(phonePermission),
    needsNotificationPermission() ? PermissionsAndroid.check(notificationPermission) : true,
    collectionNoticeActive(collectionTask),
  ]);
  return foreground.granted && foreground.android?.accuracy === "fine" && phone && notice && service;
}

async function waitForNotice(signal: AbortSignal) {
  // Expo resolves task registration before its Android service posts the notification.
  for (let retries = 0; retries < 20 && !signal.aborted; retries++) {
    if (await collectionNoticeActive(collectionTask)) return true;
    await new Promise<void>(resolve => setTimeout(resolve, 250));
  }
  return false;
}

async function unregister() {
  if (await TaskManager.isAvailableAsync() && await Location.hasStartedLocationUpdatesAsync(collectionTask)) {
    await Location.stopLocationUpdatesAsync(collectionTask);
  }
}

function interrupt() {
  generation++;
  const current = active;
  if (!current) return;
  active = null;
  current.controller.abort();
  resetCaptureEvidence(current.installationId);
  changed();
}

export function stopBackgroundCollection() {
  interrupt();
  return control(unregister);
}

bindCollection({ stop: interrupt, discard: () => control(unregister) });
subscribeMember(member => {
  const granted = active?.member ?? starting;
  if (granted?.id === member.id && (!member.enrolled || !member.consent.manual ||
      !member.consent.background || member.consent.revision !== granted.consent.revision)) {
    void stopBackgroundCollection().catch(() => undefined);
  }
});

// A process relaunch has no active user-started lease. Remove any stale OS registration.
export function reconcileBackgroundCollection() {
  if (Platform.OS !== "android") return Promise.resolve();
  return control(async () => {
    if (!active) {
      await unregister();
    } else if (!await Location.hasStartedLocationUpdatesAsync(collectionTask) || !await stillPermitted()) {
      interrupt();
      await unregister();
    }
  });
}

export async function startBackgroundCollection(member: Member, accessToken: AccessToken): Promise<StartResult> {
  if (active) return "running";
  if (starting) return "cancelled";
  if (AppState.currentState !== "active") return "foreground";
  const started = generation;
  starting = member;
  try {
    if (Platform.OS !== "android" || !await TaskManager.isAvailableAsync()) return "unavailable";
    const origin = apiOrigin();
    if (!origin || !await canCapture(member, true)) return "consent";
    if (generation !== started) return "cancelled";
    if (!await requestPermissions()) return "permission";
    if (generation !== started) return "cancelled";
    if (AppState.currentState !== "active") return "foreground";
    const token = await accessToken();
    if (!token) return "unavailable";
    const installationId = await ensureInstallation(member.id, token);
    let ready!: (started: boolean) => void;
    const next = {
      member, installationId, scope: { origin, account: member.id }, accessToken,
      controller: new AbortController(), processing: false,
      ready: new Promise<boolean>(resolve => { ready = resolve; }),
    };
    return await control(async () => {
      if (generation !== started || !await canCapture(member, true)) return "cancelled";
      await unregister();
      if (generation !== started) return "cancelled";
      if (AppState.currentState !== "active") return "foreground";
      active = next;
      try {
        await Location.startLocationUpdatesAsync(collectionTask, {
          accuracy: Location.Accuracy.High, timeInterval: automaticInterval, distanceInterval: 0,
          foregroundService: {
            notificationTitle: "Sagapps background collection",
            notificationBody: "Open Sagapps to stop background collection.",
            killServiceOnDestroy: true,
          },
        });
        const posted = await waitForNotice(next.controller.signal);
        if (active !== next) return "cancelled";
        if (!posted) throw new Error("Collection notification unavailable");
        ready(true);
        changed();
        return "running";
      } catch {
        if (active === next) interrupt();
        await unregister().catch(() => undefined);
        return "unavailable";
      } finally {
        ready(false);
      }
    });
  } catch {
    return "unavailable";
  } finally {
    starting = null;
  }
}

TaskManager.defineTask<{ locations: Location.LocationObject[] }>(collectionTask, async ({ data, error }) => {
  const job = active;
  if (!job || job.processing || error || !data?.locations?.length) return;
  job.processing = true;
  const { member, installationId, scope, controller } = job;
  const { signal } = controller;
  try {
    if (!await job.ready || signal.aborted) return;
    if (!await stillPermitted() || !await canCapture(member, true)) {
      if (!signal.aborted) await stopBackgroundCollection();
      return;
    }
    const status = await readStatus(scope);
    const now = Date.now();
    if (signal.aborted || (status.lastOpportunity !== null && now - status.lastOpportunity < automaticInterval)) return;
    await saveStatus(scope, { ...status, lastOpportunity: now });
    if (signal.aborted) return;

    const fix = data.locations.reduce((newest, item) => item.timestamp > newest.timestamp ? item : newest);
    const result = await captureReading({
      member, installationId, context: "unknown", automatic: true, allowedCells, carrierAliases, fix, signal,
      activeTest: member.consent.probes,
      accessToken: async () => {
        if (signal.aborted) return null;
        const token = await job.accessToken();
        if (!token || signal.aborted) return null;
        const latest = await loadMember(token, member.id);
        return signal.aborted || !latest.consent.probes ? null : token;
      },
      checkPermissions: stillPermitted,
    });
    if (signal.aborted) return;
    const saved = result.kind === "reading" && await enqueue(scope, result.payload, signal);
    if (signal.aborted) return;
    await saveStatus(scope, {
      lastOpportunity: now,
      lastCapture: result.kind === "reading" && saved ? result.payload.captured_at : status.lastCapture,
      lastReason: result.kind === "skipped" ? result.reason : saved ? null : "queue",
    });
  } catch {
    if (!signal.aborted) await stopBackgroundCollection().catch(() => undefined);
  } finally {
    job.processing = false;
  }
});
