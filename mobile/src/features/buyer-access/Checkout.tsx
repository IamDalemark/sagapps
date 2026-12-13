import { useEffect, useRef, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { requestId } from "../../../modules/radio";
import { AuthError } from "../../api";
import { useSession } from "../identity/Session";
import { type Attempt, type Quote, type Selection, submit } from "./orders";

type Props = {
  area: string;
  week: string;
  eligible?: boolean;
  disabledReason?: string;
  availableSkus?: ("area-week" | "area-pass")[];
  onPurchased: () => void;
};

type Stage =
  | { kind: "choose"; notice?: string }
  | { kind: "review"; quote: Quote }
  | { kind: "sending" }
  | { kind: "retry"; attempt: Attempt }
  | { kind: "confirmed"; quote: Quote };

function Button({ label, onPress, secondary }: { label: string; onPress: () => void; secondary?: boolean }) {
  return (
    <Pressable accessibilityRole="button" onPress={onPress}
      style={({ pressed }) => [styles.button, secondary && styles.secondary, pressed && styles.pressed]}>
      <Text style={[styles.label, secondary && styles.dark]}>{label}</Text>
    </Pressable>
  );
}

function Terms({ quote }: { quote: Quote }) {
  const pass = quote.sku === "area-pass";
  const expiry = new Date(quote.expires_at).toLocaleString("en-PH", {
    timeZone: "Asia/Manila", month: "short", day: "numeric", hour: "numeric", minute: "2-digit", second: "2-digit",
  });
  const price = (quote.centavos / 100).toLocaleString("en-PH", {
    minimumFractionDigits: 2, maximumFractionDigits: 2,
  });
  return (
    <View style={styles.terms}>
      <Text style={styles.price}>PHP {price}</Text>
      <Text style={styles.body}>{pass ? "All released weeks" : "Selected week only"} · {quote.duration_days} days from confirmation · No automatic renewal.</Text>
      <Text style={styles.body}>
        Simulated revenue is allocated to the week of {quote.week}{pass ? ", the latest released week" : ""}.
      </Text>
      <Text style={styles.detail}>Quote expires {expiry} Manila time</Text>
    </View>
  );
}

export function Checkout(props: Props) {
  const { signedIn } = useSession();
  if (!signedIn || props.eligible === false) {
    return (
      <Text style={styles.body}>
        {!signedIn
          ? "Sign in as a buyer to preview pricing."
          : props.disabledReason || "Insufficient evidence for purchase."}
      </Text>
    );
  }
  // A different report must never inherit controls for an earlier quote.
  return <Purchase key={props.area + "/" + props.week} {...props} />;
}

function Purchase({ area, week, availableSkus, onPurchased }: Props) {
  const { accessToken } = useSession();
  const [stage, setStage] = useState<Stage>({ kind: "choose" });
  const active = useRef<AbortController | null>(null);

  useEffect(() => () => {
    active.current?.abort();
    active.current = null;
  }, []);

  useEffect(() => {
    if (stage.kind !== "review") return;
    const timer = setTimeout(() => {
      setStage({ kind: "choose", notice: "Quote expired. Request a new price." });
    }, Math.max(0, Date.parse(stage.quote.expires_at) - Date.now()));
    return () => clearTimeout(timer);
  }, [stage]);

  async function send(attempt: Attempt) {
    if (active.current) return;
    const controller = new AbortController();
    active.current = controller;
    setStage({ kind: "sending" });
    let result: Quote;
    try {
      const token = await accessToken();
      if (controller.signal.aborted) return;
      result = await submit(token, attempt, controller);
    } catch (error) {
      if (active.current !== controller) return;
      if (error instanceof AuthError && [401, 403].includes(error.status)) {
        setStage({ kind: "choose", notice: "Sign in with an authorized buyer account." });
      } else if (error instanceof AuthError && error.status === 409) {
        setStage({ kind: "choose", notice: "Order unavailable. Check the release week or existing access." });
      } else {
        // A confirmation may already have committed. Only retry that exact request.
        setStage({ kind: "retry", attempt });
      }
      return;
    } finally {
      if (active.current === controller) active.current = null;
    }
    if (controller.signal.aborted) return;
    if (attempt.kind === "quote") setStage({ kind: "review", quote: result });
    else if (attempt.kind === "cancellation") setStage({ kind: "choose", notice: "Quote cancelled" });
    else {
      setStage({ kind: "confirmed", quote: result });
      onPurchased();
    }
  }

  function begin(sku: Selection["sku"]) {
    void send({ kind: "quote", selection: { sku, area, week }, key: requestId() });
  }

  function finish(quote: Quote, kind: "confirmation" | "cancellation") {
    if (Date.parse(quote.expires_at) <= Date.now()) {
      setStage({ kind: "choose", notice: "Quote expired. Request a new price." });
      return;
    }
    void send({ kind, quote, key: requestId() });
  }

  return (
    <View style={styles.card}>
      <Text style={styles.badge}>TEST ONLY</Text>
      <Text accessibilityRole="header" style={styles.title}>Simulated checkout</Text>
      <Text style={styles.body}>No money changes hands. No payment details are needed.</Text>
      <Text style={styles.detail}>Area {area} · Week of {week}</Text>
      <View accessibilityLiveRegion="polite" style={styles.actions}>
        {stage.kind === "choose" && <>
          {stage.notice && <Text style={styles.notice}>{stage.notice}</Text>}
          {(!availableSkus || availableSkus.includes("area-week")) && (
            <Button label="Quote one week" onPress={() => begin("area-week")} />
          )}
          {(!availableSkus || availableSkus.includes("area-pass")) && (
            <Button label="Quote area pass" secondary onPress={() => begin("area-pass")} />
          )}
          <Text style={styles.body}>For an area pass, select the latest released week.</Text>
        </>}
        {stage.kind === "sending" && <Text style={styles.body}>Checking order…</Text>}
        {stage.kind === "review" && <>
          <Terms quote={stage.quote} />
          <Button label="Confirm simulation" onPress={() => finish(stage.quote, "confirmation")} />
          <Button label="Cancel quote" secondary onPress={() => finish(stage.quote, "cancellation")} />
        </>}
        {stage.kind === "retry" && <>
          <Text style={styles.notice}>We couldn’t verify the result. Retry this same request.</Text>
          <Button label={"Retry " + stage.attempt.kind} onPress={() => void send(stage.attempt)} />
        </>}
        {stage.kind === "confirmed" && <>
          <Text style={styles.notice}>Simulation confirmed</Text>
          <Text selectable style={styles.detail}>Order {stage.quote.id}</Text>
        </>}
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  card: { backgroundColor: "#FAFAF5", padding: 20, gap: 10, borderRadius: 20 },
  badge: { alignSelf: "flex-start", backgroundColor: "#F9EBC5", color: "#664604", paddingVertical: 6,
    paddingHorizontal: 10, borderRadius: 10, fontWeight: "700", letterSpacing: 1 },
  title: { fontSize: 24, color: "#123632", fontWeight: "700" },
  body: { fontSize: 16, lineHeight: 23, color: "#425C57" },
  detail: { fontSize: 14, lineHeight: 21, color: "#325550" },
  terms: { padding: 16, backgroundColor: "#E6F1EA", borderRadius: 14, gap: 8 },
  price: { color: "#123632", fontWeight: "800", fontSize: 28 },
  actions: { gap: 10, marginTop: 4 },
  notice: { color: "#123632", fontWeight: "600", fontSize: 17, lineHeight: 24 },
  button: { minHeight: 48, padding: 14, borderRadius: 14, backgroundColor: "#005E54", alignItems: "center" },
  secondary: { backgroundColor: "#DEF1E8" },
  pressed: { opacity: 0.75 },
  label: { fontSize: 16, fontWeight: "700", color: "white" },
  dark: { color: "#005646" },
});
