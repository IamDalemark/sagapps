import { Link, useFocusEffect } from "expo-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { useMeasurementAccess } from "../features/measurements/access";
import { pending, queueSummary, type QueueScope } from "../features/measurements/queue";
import { Balance } from "../features/rewards/Balance";
import { Receipt } from "../features/proofs/Receipt";
import { Decision } from "../features/verification/Decision";

type Accepted = { digest?: string; reading_id: string; captured_at: string; carrier: string; radio: string; outcome: string };
const outcome: Record<string, string> = { measured: "Speed test", signal_only: "Signal reading", no_service: "No service observed" };
const manilaTime = new Intl.DateTimeFormat("en-PH", {
  timeZone: "Asia/Manila", dateStyle: "medium", timeStyle: "short",
});

async function historyPage(scope: QueueScope, bearer: string, signal: AbortSignal, cursor?: string) {
  const url = scope.origin + "/v1/me/readings?limit=25" + (cursor ? "&cursor=" + encodeURIComponent(cursor) : "");
  const response = await fetch(url, {
    credentials: "omit", redirect: "error", signal, headers: { Authorization: "Bearer " + bearer },
  });
  if (!response.ok) throw new Error("History unavailable");
  const body: { items?: Accepted[]; next_cursor?: unknown } = await response.json();
  if (!Array.isArray(body?.items)) throw new Error("History unavailable");
  const items = body.items.filter(item => item && typeof item.reading_id === "string" &&
    typeof item.captured_at === "string" && Number.isFinite(Date.parse(item.captured_at)) &&
    ["Globe", "Smart", "DITO"].includes(item.carrier) &&
    ["LTE", "NR", "unknown"].includes(item.radio) && Object.hasOwn(outcome, item.outcome));
  return { items, cursor: typeof body.next_cursor === "string" ? body.next_cursor : undefined };
}

function Reading({ item }: { item: Accepted }) {
  const network = item.radio === "unknown" ? item.carrier : item.carrier + " " + item.radio;
  return (
    <View style={s.entry}>
      <Text style={s.label}>{outcome[item.outcome]} · {network}</Text>
      <Text style={s.body}>{manilaTime.format(new Date(item.captured_at))} Manila time</Text>
    </View>
  );
}

function Readings({ scope, bearer }: { scope: QueueScope; bearer(): Promise<string | null> }) {
  const current = useRef<AbortController | null>(null);
  const token = useRef(bearer);
  useEffect(() => { token.current = bearer; }, [bearer]);
  const [queued, setQueued] = useState<Accepted[]>([]);
  const [summary, setSummary] = useState<Awaited<ReturnType<typeof queueSummary>> | null>(null);
  const [accepted, setAccepted] = useState<Accepted[] | null>(null);
  const [cursor, setCursor] = useState<string>();
  const [unavailable, setUnavailable] = useState(false);
  const [localUnavailable, setLocalUnavailable] = useState(false);
  const [busy, setBusy] = useState(false);
  const { origin, account } = scope;

  const load = useCallback(async (page?: string) => {
    if (current.current) return;
    const controller = new AbortController();
    current.current = controller;
    const { signal } = controller;
    const timeout = setTimeout(() => controller.abort(), 15_000);
    const scope = { origin, account };
    setBusy(true);
    setUnavailable(false);
    try {
      if (!page) {
        try {
          const count = await queueSummary(scope);
          const items = await pending(scope);
          if (!signal.aborted) {
            setSummary(count);
            setQueued(items.map(({ envelope }) => envelope.payload));
            setLocalUnavailable(false);
          }
        } catch {
          if (!signal.aborted) setLocalUnavailable(true);
        }
      }
      const bearer = await token.current();
      if (!bearer || signal.aborted) throw new Error("History unavailable");
      const next = await historyPage(scope, bearer, signal, page);
      if (signal.aborted) return;
      setAccepted(previous => {
        if (!page || !previous) return next.items;
        const ids = new Set(previous.map(item => item.reading_id));
        return [...previous, ...next.items.filter(item => !ids.has(item.reading_id))];
      });
      setCursor(next.cursor);
    } catch {
      if (current.current === controller) setUnavailable(true);
    } finally {
      clearTimeout(timeout);
      if (current.current === controller) {
        current.current = null;
        setBusy(false);
      }
    }
  }, [account, origin]);

  useFocusEffect(useCallback(() => {
    void load();
    return () => {
      current.current?.abort();
      current.current = null;
    };
  }, [load]));

  return (
    <>
      <Pressable accessibilityRole="button" disabled={busy} onPress={() => load()}>
        <Text style={s.link}>{busy ? "Checking history…" : "Refresh history"}</Text>
      </Pressable>
      <View style={s.section}>
        <Text accessibilityRole="header" style={s.heading}>Queued on this phone</Text>
        {localUnavailable ? <Text style={s.body}>Local queue unavailable.</Text> :
          summary && <Text style={s.body}>{summary.queued} queued · {summary.expired} expired · {summary.discarded} discarded</Text>}
        {queued.map(item => <Reading key={item.reading_id} item={item} />)}
      </View>
      <View style={s.section}>
        <Text accessibilityRole="header" style={s.heading}>Accepted by the service</Text>
        {unavailable && <Text style={s.body}>Reconnect to refresh accepted readings.</Text>}
        {accepted?.length === 0 && <Text style={s.body}>No accepted readings yet.</Text>}
        {accepted?.map(item => (
          <View key={item.reading_id}>
            <Reading item={item} />
            <Decision scope={scope} readingId={item.reading_id} accessToken={bearer} />
            {item.digest && <Receipt key={item.digest} origin={origin} readingId={item.reading_id}
              digest={item.digest} accessToken={bearer} />}
          </View>
        ))}
        {cursor && <Pressable accessibilityRole="button" disabled={busy} onPress={() => load(cursor)}>
          <Text style={s.link}>Load older readings</Text>
        </Pressable>}
      </View>
      <Balance origin={origin} bearer={bearer} />
    </>
  );
}

export default function History() {
  const { access, signedIn, failed, reload, accessToken } = useMeasurementAccess(false);
  return (
    <SafeAreaView style={s.screen}>
      <ScrollView contentContainerStyle={s.content}>
        <View style={s.row}>
          <Link href="/measure" style={s.link}>‹ Measure</Link>
          <Link href="/earnings" style={s.link}>Earnings</Link>
          <Link href="/" style={s.link}>Coverage map</Link>
        </View>
        <Text accessibilityRole="header" style={s.title}>History</Text>
        {!signedIn ? <Link href="/account" style={s.link}>Sign in to view history</Link> :
          access ? <Readings key={JSON.stringify(access.scope)} scope={access.scope} bearer={accessToken} /> :
            failed ? <Pressable accessibilityRole="button" onPress={reload}>
              <Text style={s.link}>Couldn’t open history. Try again</Text>
            </Pressable> : <Text style={s.body}>Opening history…</Text>}
      </ScrollView>
    </SafeAreaView>
  );
}

const s = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#FAFAF5" },
  content: { maxWidth: 560, width: "100%", alignSelf: "center", padding: 22, gap: 16 },
  row: { flexDirection: "row", justifyContent: "space-between", flexWrap: "wrap" },
  title: { fontSize: 30, color: "#123632", fontWeight: "700", letterSpacing: -0.8 },
  heading: { fontSize: 20, color: "#123632", fontWeight: "700" },
  label: { fontSize: 16, color: "#123632", fontWeight: "700" },
  body: { fontSize: 16, color: "#35564F", lineHeight: 23 },
  link: { fontSize: 16, color: "#005646", fontWeight: "700", paddingVertical: 14 },
  section: { gap: 10 },
  entry: { borderTopWidth: 1, borderColor: "#B5C8C0", gap: 4, paddingVertical: 12 },
});
