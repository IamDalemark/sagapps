import { requireOptionalNativeModule } from "expo";

export type RadioDiagnostic = {
  state:
    | "unavailable"
    | "airplane_mode"
    | "data_disabled"
    | "roaming"
    | "out_of_service"
    | "unknown_signal"
    | "available";
  radio?: "LTE" | "NR" | "unknown";
  route?: "wifi" | "vpn" | "cellular" | "none" | "unknown";
  operator?: string | null;
  homeOperator?: string | null;
  routeToken?: string;
  simReady?: boolean;
  signalAgeMs?: number | null;
  signalDbm?: number | null;
  signalType?: "lte_rsrp" | "nr_ss_rsrp" | null;
};

type Adapter = { diagnose(includeSignal: boolean): Promise<RadioDiagnostic> };

// Explicit one-shot diagnostic only. No permission prompt or background listeners.
export async function diagnoseRadio(includeSignal = true): Promise<RadioDiagnostic> {
  const unavailable = { state: "unavailable" } as const;
  const adapter = requireOptionalNativeModule<Adapter>("SagappsRadio");
  if (!adapter) return unavailable;
  try {
    return await adapter.diagnose(includeSignal);
  } catch {
    return unavailable;
  }
}

type SigningAdapter = {
  installationPublicKey(): Promise<string>;
  signCanonical(canonical: string): Promise<string>;
  requestId(): string;
};

function signingAdapter() {
  const adapter = requireOptionalNativeModule<SigningAdapter>("SagappsRadio");
  if (!adapter) throw new Error("Android signing unavailable");
  return adapter;
}

export const installationPublicKey = () => signingAdapter().installationPublicKey();
export const signCanonical = (canonical: string) => signingAdapter().signCanonical(canonical);
export const requestId = () => signingAdapter().requestId();

export async function powerAllowed(): Promise<boolean> {
  try {
    const adapter = requireOptionalNativeModule<{ powerAllowed(): Promise<boolean> }>("SagappsRadio");
    return !!adapter && await adapter.powerAllowed();
  } catch {
    return false;
  }
}

export async function collectionNoticeActive(taskName: string): Promise<boolean> {
  try {
    const adapter = requireOptionalNativeModule<{
      collectionNoticeActive(taskName: string): Promise<boolean>;
    }>("SagappsRadio");
    return !!adapter && await adapter.collectionNoticeActive(taskName);
  } catch {
    return false;
  }
}
