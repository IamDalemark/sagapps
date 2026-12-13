import { useEffect, useState, useSyncExternalStore } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import type { Member } from "../identity/collection";
import {
  automaticInterval, backgroundRunning, backgroundStatus, startBackgroundCollection, stopBackgroundCollection,
  subscribeBackground,
} from "./background";

const startMessage = {
  running: "",
  consent: "Save consent for background collection before starting.",
  permission: "Allow precise location, phone state and notifications to start.",
  foreground: "Keep Sagapps visible and tap Start again.",
  unavailable: "Background collection couldn’t start. Try again.",
  cancelled: "",
};

const skipMessage: Record<string, string> = {
  power: "Charge your phone or turn off battery saver.",
  permission: "Collection permissions are unavailable.",
  location: "A recent, accurate fix was unavailable.",
  area: "The last check was outside the pilot area.",
  radio: "The phone couldn’t identify an eligible mobile network.",
  waiting_for_outage: "Waiting for another eligible out-of-service observation.",
  no_signal: "A current signal reading was unavailable.",
  queue: "The last reading couldn’t be queued.",
};

const manilaTime = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium", timeStyle: "short", timeZone: "Asia/Manila",
});

export function BackgroundCollection({ member, accessToken }: {
  member: Member;
  accessToken: () => Promise<string | null>;
}) {
  const running = useSyncExternalStore(subscribeBackground, backgroundRunning);
  const [status, setStatus] = useState<Awaited<ReturnType<typeof backgroundStatus>> | null>(null);
  const [message, setMessage] = useState("");
  const [loading, setLoading] = useState(false);
  const [now, setNow] = useState(Date.now);
  const nextEligibleAt = status?.lastOpportunity == null ? null : status.lastOpportunity + automaticInterval;

  useEffect(() => {
    let mounted = true;
    let request = 0;
    setStatus(null);
    const refresh = () => {
      const version = ++request;
      void backgroundStatus(member.id).then(next => {
        if (mounted && version === request) setStatus(next);
      }).catch(() => {
        if (mounted && version === request) setStatus(null);
      });
    };
    refresh();
    const unsubscribe = subscribeBackground(refresh);
    return () => { mounted = false; unsubscribe(); };
  }, [member.id]);

  useEffect(() => {
    const current = Date.now();
    setNow(current);
    if (nextEligibleAt == null || nextEligibleAt <= current) return;
    const timer = setTimeout(() => setNow(Date.now()), nextEligibleAt - current);
    return () => clearTimeout(timer);
  }, [nextEligibleAt]);

  async function start() {
    setLoading(true);
    setMessage("");
    try {
      setMessage(startMessage[await startBackgroundCollection(member, accessToken)]);
    } finally {
      setLoading(false);
    }
  }

  const eligible = member.enrolled && member.consent.manual && member.consent.background;
  return (
    <View style={s.section}>
      <Text accessibilityRole="header" style={s.heading}>Background collection</Text>
      <Text style={s.body}>{running ? "Running" : "Stopped"}</Text>
      <Text style={s.body}>
        {status?.lastCapture ? "Last reading saved " + manilaTime.format(new Date(status.lastCapture)) + " Manila time" :
          "No background reading saved yet."}
      </Text>
      {eligible && nextEligibleAt !== null && (
        <Text style={s.body}>{nextEligibleAt > now ?
          "Next eligible after " + manilaTime.format(nextEligibleAt) + " Manila time" :
          "Eligible for the next Android location update."}</Text>
      )}
      {status?.lastReason && (
        <Text style={s.body}>{skipMessage[status.lastReason] ?? "The last check didn’t yield a usable reading."}</Text>
      )}
      {eligible && !running && (
        <>
          <Text style={s.body}>Android controls when checks run. Reopen Sagapps to start again if collection stops.</Text>
          <Pressable accessibilityRole="button" accessibilityState={{ disabled: loading }}
            disabled={loading} onPress={start} style={s.action}>
            <Text style={s.label}>{loading ? "Starting…" : "Start background collection"}</Text>
          </Pressable>
        </>
      )}
      {!!message && <Text accessibilityLiveRegion="polite" style={s.body}>{message}</Text>}
    </View>
  );
}

export function BackgroundStop() {
  const running = useSyncExternalStore(subscribeBackground, backgroundRunning);
  const [stopFailed, setStopFailed] = useState(false);
  if (!running && !stopFailed) return null;
  async function stop() {
    setStopFailed(false);
    try {
      await stopBackgroundCollection();
    } catch {
      setStopFailed(true);
    }
  }
  return (
    <SafeAreaView edges={["bottom"]} style={s.banner}>
      <Text style={s.body}>{stopFailed ? "Try again to dismiss the collection notification." : "Background collection is running"}</Text>
      <Pressable accessibilityRole="button" onPress={stop} style={s.action}>
        <Text style={s.label}>{stopFailed ? "Retry stop" : "Stop background collection"}</Text>
      </Pressable>
    </SafeAreaView>
  );
}

const s = StyleSheet.create({
  section: { gap: 8 },
  heading: { color: "#123632", fontSize: 20, fontWeight: "700" },
  body: { color: "#35564F", fontSize: 16, lineHeight: 23 },
  banner: { backgroundColor: "#DEF1E8", paddingHorizontal: 20, paddingTop: 8, gap: 2 },
  action: { minHeight: 48, justifyContent: "center", alignSelf: "flex-start" },
  label: { color: "#005646", fontSize: 16, fontWeight: "700" },
});
