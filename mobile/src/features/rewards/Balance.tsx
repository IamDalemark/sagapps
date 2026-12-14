import { Link, useFocusEffect } from "expo-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";

const kinds = { base: "Base", bonus: "Gap bonus", revenue: "Revenue share" };
const statuses = {
  awaiting_funding: "Awaiting funding", payable: "Open", reserved: "Reserved",
  paid: "Paid", reversed: "Reversed", excluded: "Excluded",
};
const reasons: Record<string, string> = {
  routine: "Routine reading", routine_daily_cap: "Daily routine limit",
  routine_slot_used: "Already credited for this time and network",
  matched_bonus: "Matched offer", matched_base: "Matched reading", bonus_forfeited: "Offer forfeited",
  revenue_share: "Simulated order", wallet_deadline_expired: "Wallet deadline passed",
};
type Kind = keyof typeof kinds;
type Entry = {
  kind: Kind; status: keyof typeof statuses; amount_micro_sgp: string; reason: string;
  week: string; proof_pending: boolean; wallet_deadline: string | null;
};
type Page = {
  wallet_linked: boolean; next_cursor: string | null; items: Entry[];
  totals: Record<Kind, Record<"open" | "reserved" | "paid" | "reversed", string>>;
};

export function formatSgp(value: string) {
  if (typeof value !== "string" || !/^\d+$/.test(value)) throw new Error("Invalid micro-SGP");
  const digits = value.padStart(7, "0");
  return digits.slice(0, -6) + "." + digits.slice(-6);
}

const order = Object.keys(kinds) as Kind[];

function validate(page: Page) {
  if (!Array.isArray(page.items) || typeof page.wallet_linked !== "boolean" ||
    (page.next_cursor !== null && !/^\d+$/.test(page.next_cursor))) throw new Error("Invalid earnings");
  for (const kind of order) {
    const t = page.totals[kind];
    [t.open, t.reserved, t.paid, t.reversed].forEach(formatSgp);
  }
  for (const item of page.items) {
    formatSgp(item.amount_micro_sgp);
    if (!Object.hasOwn(kinds, item.kind) || !Object.hasOwn(statuses, item.status) ||
        typeof item.reason !== "string" || typeof item.week !== "string" ||
        (item.wallet_deadline !== null && !Number.isFinite(Date.parse(item.wallet_deadline)))) {
      throw new Error("Invalid entry");
    }
  }
  return page;
}

const deadline = new Intl.DateTimeFormat("en-PH", { timeZone: "Asia/Manila", dateStyle: "medium", timeStyle: "short" });

export function Balance({ origin, bearer }: { origin: string; bearer(): Promise<string | null> }) {
  const [page, setPage] = useState<Page>();
  const [state, setState] = useState<"busy" | "ready" | "failed">("busy");
  const token = useRef(bearer);
  useEffect(() => { token.current = bearer; }, [bearer]);
  const active = useRef<AbortController | null>(null);
  const load = useCallback(async (cursor?: string) => {
    active.current?.abort();
    const controller = new AbortController();
    active.current = controller;
    const timer = setTimeout(() => controller.abort(), 15000);
    setState("busy");
    if (!cursor) setPage(undefined);
    try {
      const auth = await token.current();
      if (!auth || controller.signal.aborted) throw new Error("Session unavailable");
      const response = await fetch(origin + "/v1/me/earnings" + (cursor ? "?cursor=" + encodeURIComponent(cursor) : ""), {
        credentials: "omit", redirect: "error", signal: controller.signal, headers: { Authorization: "Bearer " + auth },
      });
      if (!response.ok) throw new Error("Earnings unavailable");
      const next = validate(await response.json());
      if (active.current !== controller) return;
      setPage(previous => previous && cursor ? { ...next, items: previous.items.concat(next.items) } : next);
      setState("ready");
    } catch {
      if (active.current === controller) setState("failed");
    } finally {
      clearTimeout(timer);
    }
  }, [origin]);

  useFocusEffect(useCallback(() => {
    void load();
    return () => { active.current?.abort(); active.current = null; };
  }, [load]));

  return <View style={s.group}>
    <Text accessibilityRole="header" style={s.title}>Test SGP · No cash value</Text>
    {page && <>
      {!page.wallet_linked && <Link style={s.action} href="/settings">No wallet linked · Wallet settings</Link>}
      {order.map(kind => {
        const t = page.totals[kind];
        return <View key={kind} style={s.card}>
          <Text style={s.label}>{kinds[kind]}</Text>
          <Text style={s.body}>Open {formatSgp(t.open)} · Reserved {formatSgp(t.reserved)}</Text>
          <Text style={s.body}>Paid {formatSgp(t.paid)} · Reversed {formatSgp(t.reversed)}</Text>
        </View>;
      })}
      <Text style={s.body}>Open includes credits awaiting funding or proof. Reserved credits are pending. A broadcast payout cannot be redirected.</Text>
      {page.items.length === 0 && <Text style={s.body}>No earnings yet.</Text>}
      {page.items.map((entry, index) => <View key={index} style={s.entry}>
        <Text style={s.label}>{kinds[entry.kind]} · {formatSgp(entry.amount_micro_sgp)} test SGP</Text>
        <Text style={s.body}>{statuses[entry.status]} · {reasons[entry.reason] ?? entry.reason}</Text>
        <Text style={s.body}>Week of {entry.week}{entry.proof_pending ? " · Proof pending" : ""}</Text>
        {entry.wallet_deadline && <Text style={s.warning}>Link by {deadline.format(new Date(entry.wallet_deadline))} Manila time to keep this credit.</Text>}
      </View>)}
    </>}
    {state === "busy" ? <Text style={s.body}>Checking earnings…</Text> :
      <Pressable accessibilityRole="button" onPress={() => load(page?.next_cursor ?? undefined)}>
        <Text style={s.action}>{state === "failed" ? "Retry earnings" : page?.next_cursor ? "Older earnings" : "Refresh earnings"}</Text>
      </Pressable>}
  </View>;
}

const s = StyleSheet.create({
  group: { gap: 12 }, card: { backgroundColor: "#E4F1E9", padding: 14, borderRadius: 12, gap: 4 },
  title: { fontSize: 20, fontWeight: "700", color: "#123632" },
  label: { fontSize: 16, fontWeight: "700", color: "#123632" },
  body: { fontSize: 15, lineHeight: 22, color: "#35564F", fontVariant: ["tabular-nums"] },
  warning: { fontSize: 15, color: "#903F12" },
  entry: { gap: 4, borderTopWidth: 1, borderColor: "#B5C8C0", paddingTop: 12 },
  action: { fontWeight: "700", fontSize: 16, paddingVertical: 14, color: "#005646" },
});
