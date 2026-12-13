import { Link } from "expo-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { Pressable, ScrollView, Share, StyleSheet, Text, TextInput, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { requestId } from "../../modules/radio";
import { apiOrigin } from "../api";
import { Checkout } from "../features/buyer-access/Checkout";
import { useSession } from "../features/identity/Session";
import { ReportTable, type ReportRun } from "../features/reports/Table";

type OfferSku = "area-week" | "area-pass";

type PreviewData = {
  area: string;
  week: string;
  status: "available" | "insufficient_evidence" | "delayed" | "quarantined" | "unreleased" | "not_for_sale";
  release: {
    id: string;
    version: number;
    method: string;
    cutoff: string;
    generated_at: string;
    digest: string;
    delayed: boolean;
  } | null;
  configured_cell_count: number;
  publishable_cell_count: number;
  has_publishable_metrics: boolean;
  sellable: boolean;
  checkout_enabled: boolean;
  offers: {
    sku: OfferSku;
    centavos: number;
    label: string;
    simulated: boolean;
    duration_days: number;
  }[];
  limitations: string[];
};

type SavedRunItem = {
  id: string;
  area: string;
  week: string;
  digest: string;
  status: string;
};

const STATUS_LABELS: Record<PreviewData["status"], string> = {
  available: "Available for simulated purchase",
  insufficient_evidence: "Insufficient evidence",
  delayed: "Release delayed",
  quarantined: "Release quarantined",
  unreleased: "Not yet released",
  not_for_sale: "Not enabled for sale",
};

const DISABLED_REASONS: Record<Exclude<PreviewData["status"], "available">, string> = {
  insufficient_evidence: "Insufficient evidence for purchase.",
  delayed: "Checkout disabled while release is delayed.",
  quarantined: "Checkout disabled because this release is quarantined.",
  unreleased: "Checkout disabled until this week is released.",
  not_for_sale: "Checkout disabled for this area and week.",
};

export default function Reports() {
  const { signedIn, accessToken } = useSession();
  const [area, setArea] = useState("876875202ffffff");
  const [week, setWeek] = useState("2026-12-14");

  const [preview, setPreview] = useState<PreviewData | null>(null);
  const [previewBusy, setPreviewBusy] = useState(false);
  const [previewError, setPreviewError] = useState("");

  const [run, setRun] = useState<ReportRun | null>(null);
  const [savedRuns, setSavedRuns] = useState<SavedRunItem[]>([]);
  const [reportBusy, setReportBusy] = useState(false);
  const [reportError, setReportError] = useState("");
  const [retryLoadKey, setRetryLoadKey] = useState<string | null>(null);

  const [exportBusy, setExportBusy] = useState(false);
  const [exportNotice, setExportNotice] = useState("");

  const active = useRef<AbortController | null>(null);

  useEffect(() => () => {
    active.current?.abort();
    active.current = null;
  }, []);

  // Never keep another buyer's paid report in memory after sign-out.
  useEffect(() => {
    if (!signedIn) {
      setRun(null);
      setSavedRuns([]);
      setReportError("");
      setRetryLoadKey(null);
      setExportNotice("");
    }
  }, [signedIn]);

  const loadSavedRuns = useCallback(async () => {
    const origin = apiOrigin();
    if (!origin || !signedIn) return;
    const token = await accessToken();
    if (!token) return;
    try {
      const response = await fetch(origin + "/v1/reports?limit=25", {
        headers: { Authorization: "Bearer " + token },
        credentials: "omit",
        redirect: "error",
      });
      if (!response.ok) return;
      const body = await response.json();
      if (Array.isArray(body?.runs)) {
        setSavedRuns(body.runs);
      }
    } catch {
      // Saved list failure stays non-fatal; explicit load/preview remains usable.
    }
  }, [accessToken, signedIn]);

  useEffect(() => {
    if (signedIn) void loadSavedRuns();
  }, [signedIn, loadSavedRuns]);

  async function fetchPreview() {
    const origin = apiOrigin();
    if (!origin) {
      setPreviewError("Reports service unavailable in this build.");
      return;
    }
    const targetArea = area.trim();
    const targetWeek = week.trim();
    if (!targetArea || !targetWeek) {
      setPreviewError("Enter an area H3 index and week Monday date.");
      return;
    }
    active.current?.abort();
    const controller = new AbortController();
    active.current = controller;
    setPreviewBusy(true);
    setPreviewError("");
    setPreview(null);
    setRun(null);
    setReportError("");
    setRetryLoadKey(null);
    setExportNotice("");
    try {
      const url = `${origin}/v1/reports/preview?area=${encodeURIComponent(targetArea)}&week=${encodeURIComponent(targetWeek)}`;
      const response = await fetch(url, {
        credentials: "omit",
        redirect: "error",
        signal: controller.signal,
      });
      if (response.status === 400) {
        setPreviewError("Check the area H3 index and Monday week date.");
        return;
      }
      if (response.status === 404) {
        setPreviewError("No pilot preview found for that area and week.");
        return;
      }
      if (!response.ok) {
        setPreviewError("Couldn’t load preview. Try again.");
        return;
      }
      const data: PreviewData = await response.json();
      if (!controller.signal.aborted) {
        setPreview(data);
      }
    } catch {
      if (!controller.signal.aborted) {
        setPreviewError("Couldn’t reach the preview service. Try again.");
      }
    } finally {
      if (active.current === controller) active.current = null;
      setPreviewBusy(false);
    }
  }

  async function createOrOpenReport(existingKey?: string) {
    const origin = apiOrigin();
    if (!origin) {
      setReportError("Reports service unavailable in this build.");
      return;
    }
    const key = existingKey ?? requestId();
    setReportBusy(true);
    setReportError("");
    setExportNotice("");
    try {
      const token = await accessToken();
      if (!token) {
        setRun(null);
        setReportError("Sign in as a buyer to open authorized reports.");
        return;
      }
      const response = await fetch(origin + "/v1/reports", {
        method: "POST",
        headers: {
          Authorization: "Bearer " + token,
          "Content-Type": "application/json",
          "Idempotency-Key": key,
        },
        body: JSON.stringify({ area: area.trim(), week: week.trim() }),
        credentials: "omit",
        redirect: "error",
      });
      if (response.status === 401 || response.status === 403) {
        setRun(null);
        setRetryLoadKey(null);
        setReportError("Access expired, revoked, or unauthorized for this report.");
        return;
      }
      if (response.status === 409) {
        setRun(null);
        setRetryLoadKey(null);
        setReportError("Release is quarantined or unavailable.");
        return;
      }
      if (!response.ok) {
        setRetryLoadKey(key);
        setReportError("Couldn’t load report. Retry this request.");
        return;
      }
      const data: ReportRun = await response.json();
      setRetryLoadKey(null);
      setRun(data);
      void loadSavedRuns();
    } catch {
      setRetryLoadKey(key);
      setReportError("Couldn’t load report. Retry this request.");
    } finally {
      setReportBusy(false);
    }
  }

  async function openSavedRun(id: string) {
    const origin = apiOrigin();
    if (!origin) return;
    setReportBusy(true);
    setReportError("");
    setExportNotice("");
    try {
      const token = await accessToken();
      if (!token) {
        setRun(null);
        setReportError("Sign in as a buyer to open saved reports.");
        return;
      }
      const response = await fetch(origin + "/v1/reports/" + encodeURIComponent(id), {
        headers: { Authorization: "Bearer " + token },
        credentials: "omit",
        redirect: "error",
      });
      if (response.status === 403) {
        setRun(null);
        setReportError("Access expired or revoked for this report.");
        void loadSavedRuns();
        return;
      }
      if (response.status === 409) {
        setRun(null);
        setReportError("Release quarantined. Report is blocked.");
        return;
      }
      if (response.status === 404) {
        setRun(null);
        setReportError("Saved report unavailable.");
        return;
      }
      if (!response.ok) {
        setReportError("Couldn’t open saved report. Try again.");
        return;
      }
      const data: ReportRun = await response.json();
      setRun(data);
    } catch {
      setReportError("Couldn’t open saved report. Try again.");
    } finally {
      setReportBusy(false);
    }
  }

  async function exportCsv() {
    if (!run || exportBusy) return;
    const origin = apiOrigin();
    if (!origin) {
      setExportNotice("Reports service unavailable in this build.");
      return;
    }
    setExportBusy(true);
    setExportNotice("");
    try {
      const token = await accessToken();
      if (!token) {
        setRun(null);
        setExportNotice("Sign in as a buyer to export CSV.");
        return;
      }
      const response = await fetch(
        origin + "/v1/reports/" + encodeURIComponent(run.id) + "/csv",
        {
          headers: { Authorization: "Bearer " + token },
          credentials: "omit",
          redirect: "error",
        },
      );
      if (response.status === 403) {
        setRun(null);
        setReportError("Access expired or revoked. Export blocked.");
        return;
      }
      if (response.status === 409) {
        setRun(null);
        setReportError("Release quarantined. Export blocked.");
        return;
      }
      if (!response.ok) {
        setExportNotice("Couldn’t download CSV. Try again.");
        return;
      }
      const csvText = await response.text();
      await Share.share({
        title: `sagapps-report-${run.area}-${run.week}.csv`,
        message: csvText,
      });
    } catch {
      setExportNotice("Couldn’t export CSV. Try again.");
    } finally {
      setExportBusy(false);
    }
  }

  const checkoutDisabledReason = preview && preview.status !== "available"
    ? DISABLED_REASONS[preview.status]
    : undefined;

  return (
    <SafeAreaView style={s.screen}>
      <ScrollView contentContainerStyle={s.content}>
        <View style={s.navRow}>
          <Link href="/" style={s.link}>‹ Coverage map</Link>
          <Link href="/account" style={s.link}>Account</Link>
        </View>

        <Text accessibilityRole="header" style={s.title}>Buyer reports</Text>
        <Text style={s.body}>
          Preview public evidence before simulated checkout. Authorized reports recheck access and release status on every read and export.
        </Text>

        <View style={s.card}>
          <Text style={s.label}>Area (H3 resolution 7)</Text>
          <TextInput
            accessibilityLabel="Area H3 index"
            style={s.input}
            value={area}
            onChangeText={value => {
              setArea(value);
              setPreview(null);
              setRun(null);
              setReportError("");
            }}
            autoCapitalize="none"
            autoCorrect={false}
          />
          <Text style={s.label}>Week start (Monday YYYY-MM-DD)</Text>
          <TextInput
            accessibilityLabel="Report week"
            style={s.input}
            value={week}
            onChangeText={value => {
              setWeek(value);
              setPreview(null);
              setRun(null);
              setReportError("");
            }}
            autoCapitalize="none"
            autoCorrect={false}
          />
          <Pressable
            accessibilityRole="button"
            disabled={previewBusy}
            onPress={() => void fetchPreview()}
            style={({ pressed }) => [s.button, (pressed || previewBusy) && s.muted]}
          >
            <Text style={s.buttonLabel}>{previewBusy ? "Loading preview…" : "Preview evidence"}</Text>
          </Pressable>
          {!!previewError && (
            <View accessibilityLiveRegion="polite" style={s.errorBox}>
              <Text accessibilityRole="alert" style={s.error}>{previewError}</Text>
              <Pressable accessibilityRole="button" onPress={() => void fetchPreview()}>
                <Text style={s.link}>Retry preview</Text>
              </Pressable>
            </View>
          )}
        </View>

        {preview && (
          <View style={s.card}>
            <Text accessibilityRole="header" style={s.heading}>Release preview</Text>
            <Text style={s.statusBadge}>{STATUS_LABELS[preview.status]}</Text>
            <Text style={s.body}>
              Publishable cells: {preview.publishable_cell_count} of {preview.configured_cell_count} configured cells
            </Text>
            {preview.release && (
              <Text selectable style={s.detail}>
                Release {preview.release.id} · Digest {preview.release.digest}
              </Text>
            )}
            <Checkout
              area={preview.area}
              week={preview.week}
              eligible={preview.checkout_enabled}
              disabledReason={checkoutDisabledReason}
              availableSkus={preview.offers.map(o => o.sku)}
              onPurchased={() => void createOrOpenReport()}
            />
          </View>
        )}

        {signedIn && (
          <View style={s.card}>
            <Text accessibilityRole="header" style={s.heading}>Authorized report</Text>
            <Pressable
              accessibilityRole="button"
              disabled={reportBusy}
              onPress={() => void createOrOpenReport(retryLoadKey ?? undefined)}
              style={({ pressed }) => [s.secondaryButton, (pressed || reportBusy) && s.muted]}
            >
              <Text style={s.secondaryLabel}>
                {reportBusy
                  ? "Opening report…"
                  : retryLoadKey
                    ? "Retry loading report"
                    : "Open authorized report"}
              </Text>
            </Pressable>
            {!!reportError && (
              <Text accessibilityRole="alert" style={s.error}>{reportError}</Text>
            )}
            {savedRuns.length > 0 && (
              <View style={s.savedList}>
                <Text style={s.label}>Saved reports</Text>
                {savedRuns.map(item => (
                  <View key={item.id} style={s.savedRow}>
                    <Text style={s.detail}>{item.area} · {item.week}</Text>
                    <Pressable accessibilityRole="button" onPress={() => void openSavedRun(item.id)}>
                      <Text style={s.link}>Open saved</Text>
                    </Pressable>
                  </View>
                ))}
              </View>
            )}
          </View>
        )}

        {run && (
          <ReportTable
            run={run}
            exporting={exportBusy}
            exportNotice={exportNotice}
            onExportCsv={() => void exportCsv()}
          />
        )}
      </ScrollView>
    </SafeAreaView>
  );
}

const s = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#FAFAF5" },
  content: { maxWidth: 680, width: "100%", alignSelf: "center", padding: 20, gap: 16 },
  navRow: { flexDirection: "row", justifyContent: "space-between", flexWrap: "wrap" },
  link: { fontSize: 16, color: "#005646", fontWeight: "700", paddingVertical: 10 },
  title: { fontSize: 30, color: "#123632", fontWeight: "700", letterSpacing: -0.8 },
  heading: { fontSize: 20, color: "#123632", fontWeight: "700" },
  body: { fontSize: 16, lineHeight: 23, color: "#35564F" },
  detail: { fontSize: 14, lineHeight: 20, color: "#425C57" },
  label: { fontSize: 15, fontWeight: "700", color: "#123632" },
  card: { backgroundColor: "#FFFFFF", borderRadius: 18, padding: 18, gap: 10, borderWidth: 1, borderColor: "#D6E3DD" },
  input: { borderRadius: 12, backgroundColor: "#FAFAF5", color: "#123632", fontSize: 16, padding: 12, borderWidth: 1, borderColor: "#829B92" },
  button: { backgroundColor: "#005E54", padding: 14, borderRadius: 14, alignItems: "center", minHeight: 48, justifyContent: "center" },
  buttonLabel: { color: "#FFFFFF", fontSize: 16, fontWeight: "700" },
  secondaryButton: { backgroundColor: "#DEF1E8", padding: 14, borderRadius: 14, alignItems: "center", minHeight: 48, justifyContent: "center" },
  secondaryLabel: { color: "#005646", fontSize: 16, fontWeight: "700" },
  muted: { opacity: 0.65 },
  statusBadge: { alignSelf: "flex-start", backgroundColor: "#DEF1E8", color: "#005646", paddingHorizontal: 12, paddingVertical: 6, borderRadius: 12, fontWeight: "700" },
  errorBox: { gap: 4 },
  error: { color: "#922D25", fontSize: 15, fontWeight: "600" },
  savedList: { gap: 6, marginTop: 6 },
  savedRow: { flexDirection: "row", justifyContent: "space-between", alignItems: "center", borderTopWidth: 1, borderColor: "#E4ECE8", paddingTop: 6 },
});
