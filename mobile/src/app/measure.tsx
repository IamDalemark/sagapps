import { Link } from "expo-router";
import * as Location from "expo-location";
import { useEffect, useRef, useState } from "react";
import { PermissionsAndroid, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { bindCollection, canCapture } from "../features/identity/collection";
import { useMeasurementAccess } from "../features/measurements/access";
import { probeAllowance } from "../features/measurements/budget";
import { captureReading, resetCaptureEvidence, type ReadingContext } from "../features/measurements/capture";
import { allowedCells, carrierAliases } from "../features/measurements/policy";
import { projectedProbeBytes } from "../features/measurements/probe";
import { enqueue } from "../features/measurements/queue";

const contexts = { unknown: "Unspecified", indoor: "Indoors", outdoor: "Outdoors" };
const skipped: Record<string, string> = {
  consent: "Collection is paused. Review your choices in Settings.",
  power: "Charge your phone or turn off battery saver before measuring.",
  permission: "Allow precise location and phone state to take a measurement.",
  location: "A recent, accurate location fix is unavailable.",
  area: "This location is outside the configured pilot area.",
  radio: "The phone couldn’t identify an eligible mobile network.",
  cancelled: "Measurement stopped.",
  no_signal: "A current signal reading is unavailable.",
  waiting_for_outage: "Check again in at least 30 seconds while you’re in the same area.",
  transport: "A stable cellular connection is needed for a speed test.",
  timeout: "The speed test timed out.",
  budget: "Today’s data allowance is too low for a speed test.",
  endpoint: "The test endpoint is unavailable.",
};

export default function Measure() {
  const { access, signedIn, failed, reload, accessToken } = useMeasurementAccess(true);
  const { installationId } = access ?? {};
  const [context, setContext] = useState<ReadingContext>("unknown");
  const [remaining, setRemaining] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("");
  const run = useRef<AbortController | null>(null);

  useEffect(() => {
    if (!installationId) return;
    let active = true;
    void probeAllowance(installationId).then(result => {
      if (active) setRemaining(result.remainingBytes);
    }).catch(() => { if (active) setRemaining(null); });
    const stop = () => {
      run.current?.abort();
      resetCaptureEvidence(installationId);
    };
    const unbind = bindCollection({ stop, discard() {} });
    return () => { active = false; stop(); unbind(); };
  }, [installationId]);

  async function measure(activeTest: boolean) {
    if (!installationId || !access || run.current) return;
    const controller = new AbortController();
    run.current = controller;
    setBusy(true);
    setStatus("");
    const { signal } = controller;
    try {
      if (!await canCapture(access.member, false) || signal.aborted) {
        setStatus(skipped.consent!);
        return;
      }
      const location = await Location.requestForegroundPermissionsAsync();
      if (signal.aborted) return;
      if (!location.granted || location.android?.accuracy !== "fine" ||
          await PermissionsAndroid.request(PermissionsAndroid.PERMISSIONS.READ_PHONE_STATE) !==
          PermissionsAndroid.RESULTS.GRANTED) {
        setStatus(skipped.permission!);
        return;
      }
      const token = activeTest ? await accessToken() : null;
      const result = await captureReading({
        member: access.member, installationId, context, automatic: false,
        allowedCells, carrierAliases, signal, activeTest, token: token ?? undefined,
      });
      if (signal.aborted) {
        setStatus(skipped.cancelled!);
        return;
      }
      if (result.kind === "skipped") {
        setStatus(skipped[result.reason] ?? "A usable measurement is unavailable.");
        return;
      }
      const saved = await enqueue(access.scope, result.payload, signal);
      if (signal.aborted) {
        setStatus(skipped.cancelled!);
      } else if (!saved) {
        setStatus("Couldn’t queue this measurement.");
      } else {
        const { carrier, radio, outcome } = result.payload;
        const network = radio === "unknown" ? carrier : carrier + " " + radio;
        const label = outcome === "no_service" ? "No service observed" :
          outcome === "measured" ? "Speed test saved" : "Signal reading saved";
        setStatus(`${network} · ${label}. Queued for sync.`);
      }
    } catch {
      setStatus("Couldn’t save the measurement. Try again.");
    } finally {
      try {
        setRemaining((await probeAllowance(installationId)).remainingBytes);
      } catch {
        setRemaining(null);
      }
      run.current = null;
      setBusy(false);
    }
  }

  const quota = remaining == null ? "Allowance unavailable" :
    (remaining / 1024 / 1024).toFixed(2) + " MiB left today";

  return (
    <SafeAreaView style={s.screen}>
      <ScrollView contentContainerStyle={s.content}>
        <View style={s.row}>
          <Link href="/" style={s.link}>‹ Coverage map</Link>
          <Link href="/history" style={s.link}>History</Link>
        </View>
        <Text accessibilityRole="header" style={s.title}>Measure</Text>
        {!signedIn ? <Link href="/account" style={s.link}>Sign in to measure</Link> :
          !access && failed ? <Pressable accessibilityRole="button" onPress={reload}>
            <Text style={s.link}>Couldn’t load collection settings. Try again</Text>
          </Pressable> : !access ? <Text style={s.body}>Checking collection settings…</Text> :
            !installationId ? <Link href="/settings" style={s.link}>Manage collection permissions</Link> : (
              <>
                <View style={s.card}>
                  <Text style={s.label}>Location context</Text>
                  <View style={s.row}>
                    {(Object.keys(contexts) as ReadingContext[]).map(value => (
                      <Pressable key={value} accessibilityRole="radio" accessibilityState={{ checked: value === context }}
                        style={[s.option, value === context && s.selected]} disabled={busy} onPress={() => setContext(value)}>
                        <Text style={s.label}>{contexts[value]}</Text>
                      </Pressable>
                    ))}
                  </View>
                  <Text style={s.body}>{quota}</Text>
                  <Text style={s.body}>A short speed test uses up to {Math.ceil(projectedProbeBytes / 1024)} KiB of payload. Network overhead and map traffic use extra data.</Text>
                </View>
                <Pressable accessibilityRole="button" disabled={busy} onPress={() => measure(false)} style={s.option}>
                  <Text style={s.label}>Check signal</Text>
                </Pressable>
                <Pressable accessibilityRole="button" disabled={busy || (remaining ?? 0) < projectedProbeBytes}
                  onPress={() => measure(true)} style={[s.primary, (busy || (remaining ?? 0) < projectedProbeBytes) && s.muted]}>
                  <Text style={s.action}>Run short speed test</Text>
                </Pressable>
                {busy && <Pressable accessibilityRole="button" onPress={() => run.current?.abort()}>
                  <Text style={s.link}>Stop measurement</Text>
                </Pressable>}
                {!!status && <Text accessibilityLiveRegion="polite" style={s.body}>{status}</Text>}
                <Link href="/settings" style={s.link}>Collection & privacy settings</Link>
              </>
            )}
      </ScrollView>
    </SafeAreaView>
  );
}

const s = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#FAFAF5" },
  content: { maxWidth: 560, width: "100%", alignSelf: "center", padding: 22, gap: 16 },
  row: { flexDirection: "row", flexWrap: "wrap", justifyContent: "space-between", gap: 6 },
  title: { color: "#123632", fontWeight: "700", fontSize: 30, letterSpacing: -0.8 },
  card: { padding: 18, borderRadius: 18, gap: 12, backgroundColor: "#DEF1E8" },
  body: { color: "#35564F", fontSize: 16, lineHeight: 23 },
  label: { color: "#123632", fontSize: 16, fontWeight: "700" },
  option: { justifyContent: "center", minHeight: 48, borderRadius: 12, paddingHorizontal: 12, borderWidth: 1, borderColor: "#829B92" },
  selected: { backgroundColor: "#B9DFCD", borderColor: "#005646" },
  primary: { padding: 15, borderRadius: 12, backgroundColor: "#005E54" },
  action: { color: "#FFF", fontSize: 16, fontWeight: "700", textAlign: "center" },
  muted: { opacity: 0.55 },
  link: { color: "#005646", fontSize: 16, fontWeight: "700", paddingVertical: 14 },
});
