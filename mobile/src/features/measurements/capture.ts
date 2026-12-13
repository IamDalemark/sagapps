import * as Location from "expo-location";
import { diagnoseRadio, powerAllowed, requestId, type RadioDiagnostic } from "../../../modules/radio";
import { pilotCell } from "../../boundaries";
import { canCapture, type Member } from "../identity/collection";
import { OfflineTracker } from "./offline";
import { runProbe } from "./probe";

export type Carrier = "Globe" | "Smart" | "DITO";
export type ReadingContext = "indoor" | "outdoor" | "unknown";

type CaptureBase = {
  reading_id: string;
  installation_id: string;
  consent_revision: number;
  captured_at: string;
  cell: string;
  accuracy_m: number;
  carrier: Carrier;
  radio: "LTE" | "NR" | "unknown";
  context: ReadingContext;
  automatic: boolean;
  signal_type: "lte_rsrp" | "nr_ss_rsrp" | null;
  signal_dbm: number | null;
};

export type ProbeMetrics = {
  probe_id: string;
  download_kbps: number;
  upload_kbps: number;
  latency_ms: number;
};

export type ReadingPayload = CaptureBase & {
  outcome: "measured" | "signal_only" | "no_service";
  probe_id: string | null;
  download_kbps: number | null;
  upload_kbps: number | null;
  latency_ms: number | null;
  null_reason: "passive" | "no_service" | "signal_unavailable" | null;
  outage_seconds: number | null;
};

export type CaptureOptions = {
  member: Member;
  installationId: string;
  automatic: boolean;
  context: ReadingContext;
  allowedCells: readonly string[];
  carrierAliases: Readonly<Record<string, Carrier>>;
  signal: AbortSignal;
  fix?: Location.LocationObject;
  checkPermissions?: () => Promise<boolean>;
};

type SkipReason = "cancelled" | "consent" | "power" | "permission" | "location" | "area" | "radio" |
  "waiting_for_outage";
type CaptureResult = { kind: "skipped"; reason: SkipReason } | {
  kind: "sample";
  base: CaptureBase;
  passive: ReadingPayload | null;
  outage: ReadingPayload | null;
  stableCellular(): Promise<boolean>;
};

const offline = new OfflineTracker();
const noMetrics = { probe_id: null, download_kbps: null, upload_kbps: null, latency_ms: null };

export function measured(base: CaptureBase, metrics: ProbeMetrics): ReadingPayload {
  return {
    ...base,
    probe_id: metrics.probe_id,
    download_kbps: metrics.download_kbps,
    upload_kbps: metrics.upload_kbps,
    latency_ms: metrics.latency_ms,
    outcome: "measured",
    null_reason: base.signal_dbm === null ? "signal_unavailable" : null,
    outage_seconds: null,
  };
}

function classifyCarrier(name: string | null | undefined, aliases: CaptureOptions["carrierAliases"]) {
  const key = name?.trim().toLowerCase();
  const match = key && Object.prototype.hasOwnProperty.call(aliases, key) && aliases[key];
  return match === "Globe" || match === "Smart" || match === "DITO" ? match : null;
}

function activeRadio(reading: RadioDiagnostic) {
  return reading.simReady === true && (reading.state === "available" || reading.state === "unknown_signal");
}

function signalMetrics(reading: RadioDiagnostic, radio: CaptureBase["radio"]) {
  const { signalAgeMs: age, signalDbm: dbm, signalType: type } = reading;
  if (reading.state === "available" && age != null && age >= 0 && age <= 60_000 &&
      dbm != null && Number.isInteger(dbm) &&
      ((radio === "LTE" && type === "lte_rsrp" && dbm >= -140 && dbm <= -43) ||
       (radio === "NR" && type === "nr_ss_rsrp" && dbm >= -156 && dbm <= -31))) {
    return { signal_type: type, signal_dbm: dbm };
  }
  return { signal_type: null, signal_dbm: null };
}

async function precisePermission() {
  const permission = await Location.getForegroundPermissionsAsync();
  return permission.granted && permission.android?.accuracy === "fine";
}

async function currentFix(signal: AbortSignal) {
  let timeout: ReturnType<typeof setTimeout> | undefined;
  let cancel: (() => void) | undefined;
  const interrupted = new Promise<never>((_, reject) => {
    cancel = () => reject(new Error("Location acquisition interrupted"));
    if (signal.aborted) cancel();
    else signal.addEventListener("abort", cancel, { once: true });
    timeout = setTimeout(cancel, 30_000);
  });
  try {
    return await Promise.race([
      interrupted,
      Location.getCurrentPositionAsync({ accuracy: Location.Accuracy.High }),
    ]);
  } finally {
    clearTimeout(timeout);
    if (cancel) signal.removeEventListener("abort", cancel);
  }
}

export function resetCaptureEvidence(installationId: string) {
  offline.reset(installationId);
}

export async function capture(options: CaptureOptions): Promise<CaptureResult> {
  const { member, installationId, automatic, signal, carrierAliases } = options;
  const permissions = options.checkPermissions ?? precisePermission;
  const skip = (reason: SkipReason): CaptureResult => {
    offline.reset(installationId);
    return { kind: "skipped", reason };
  };
  try {
    if (signal.aborted) return skip("cancelled");
    if (!await canCapture(member, automatic)) return skip("consent");
    if (!await powerAllowed()) return skip("power");
    if (!await permissions()) return skip("permission");
    if (signal.aborted) return skip("cancelled");

    const { coords, timestamp } = options.fix ?? await currentFix(signal);
    const age = Date.now() - timestamp;
    const accuracy = coords.accuracy;
    if (accuracy == null || !Number.isFinite(accuracy) || accuracy < 0 || accuracy > 100 ||
        !Number.isFinite(age) || age < 0 || age > 60_000) return skip("location");
    const { cell } = pilotCell(coords.latitude, coords.longitude);
    if (!options.allowedCells.includes(cell)) return skip("area");
    const reading = await diagnoseRadio();
    if (signal.aborted) return skip("cancelled");
    if (Date.now() - timestamp > 60_000) return skip("location");

    const servingCarrier = classifyCarrier(reading.operator, carrierAliases);
    const homeCarrier = classifyCarrier(reading.homeOperator, carrierAliases);
    const outOfService = reading.state === "out_of_service" && reading.route === "none" &&
      reading.simReady === true && !!reading.routeToken &&
      !!homeCarrier && (!reading.operator || servingCarrier === homeCarrier);
    const carrier = outOfService ? homeCarrier : servingCarrier;
    if (!carrier || (!outOfService && !activeRadio(reading))) return skip("radio");

    const radio = reading.radio === "LTE" || reading.radio === "NR" ? reading.radio : "unknown";
    const base: CaptureBase = {
      reading_id: requestId(), installation_id: installationId, consent_revision: member.consent.revision,
      captured_at: new Date().toISOString(), cell, accuracy_m: Math.ceil(accuracy), carrier, radio,
      context: automatic ? "unknown" : options.context, automatic, ...signalMetrics(reading, radio),
    };

    let outage: ReadingPayload | null = null;
    const routeToken = reading.routeToken;
    if (outOfService && routeToken) {
      const seconds = offline.observe(installationId, {
        cell, carrier, routeToken, atMs: performance.now(), revision: member.consent.revision,
      });
      if (seconds === null) return { kind: "skipped", reason: "waiting_for_outage" };
      outage = { ...base, ...noMetrics, outcome: "no_service", null_reason: "no_service", outage_seconds: seconds };
    } else {
      offline.reset(installationId);
    }
    const passive: ReadingPayload | null = base.signal_dbm === null ? null :
      { ...base, ...noMetrics, outcome: "signal_only", null_reason: "passive", outage_seconds: null };

    const cellular = activeRadio(reading) && reading.route === "cellular" && !!routeToken;
    return {
      kind: "sample", base, passive, outage,
      async stableCellular() {
        if (!cellular || signal.aborted) return false;
        try {
          if (!await canCapture(member, automatic) || !await powerAllowed() || !await permissions()) {
            return false;
          }
          const current = await diagnoseRadio(false);
          return !signal.aborted && activeRadio(current) && current.route === "cellular" &&
            current.routeToken === routeToken && classifyCarrier(current.operator, carrierAliases) === carrier;
        } catch {
          return false;
        }
      },
    };
  } catch {
    return skip(signal.aborted ? "cancelled" : "location");
  }
}

export async function captureReading(
  options: CaptureOptions & { activeTest: boolean; token?: string; accessToken?: () => Promise<string | null> },
): Promise<{ kind: "reading"; payload: ReadingPayload } | { kind: "skipped"; reason: string }> {
  const sample = await capture(options);
  if (sample.kind === "skipped") return sample;

  const { installationId, automatic, member, activeTest, token, accessToken, signal } = options;
  let reason = "no_signal";
  if (activeTest && (!automatic || member.consent.probes) && !sample.outage) {
    const bearer = token ?? (accessToken && await sample.stableCellular() ? await accessToken().catch(() => null) : null);
    if (bearer) {
      const result = await runProbe({
        installationId, consentRevision: member.consent.revision, automatic, token: bearer, signal,
        stableCellular: sample.stableCellular,
      });
      if (result.kind === "measured" && !signal.aborted) {
        return { kind: "reading", payload: measured(sample.base, result) };
      }
      if (result.kind === "inconclusive") reason = result.reason;
    }
  }

  if (signal.aborted) return { kind: "skipped", reason: "cancelled" };
  const payload = sample.outage ?? sample.passive;
  return payload ? { kind: "reading", payload } : { kind: "skipped", reason };
}
