import { useEffect, useRef, useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import type { QueueScope } from "../measurements/queue";

const states = {
  pending: "Pending", flagged: "Under review", verified: "Verified", rejected: "Rejected", expired: "Expired",
};
const reasons: Record<string, string> = {
  awaiting_corroboration: "Waiting for an independent reading from the same area.",
  independent_corroboration: "An independent reading corroborated this measurement.",
  invalid_observation: "The reading was incomplete or outside the allowed limits.",
  invalid_signature: "The installation signature could not be verified.",
  outside_window: "The reading arrived outside the acceptance window.",
  installation_owner_mismatch: "The installation needs review.",
  missing_probe_receipt: "The speed test receipt was missing.",
  inconsistent_probe_receipt: "The speed test details need review.",
  overlapping_or_repeated_probe: "The speed test timing needs review.",
  endpoint_unhealthy: "The test endpoint had a service problem.",
  endpoint_health_unknown: "The test endpoint’s status needs review.",
  deadline_elapsed: "The review window closed before the reading could be verified.",
  reviewer_rejected: "A reviewer rejected this reading.",
  reviewer_cleared: "Review is complete. The reading is waiting for independent corroboration.",
};
const metricLabels: Record<string, string> = {
  service_available: "Service status",
  download_kbps: "Download speed", upload_kbps: "Upload speed", latency_ms: "Latency", signal_dbm: "Signal",
};
const manilaTime = new Intl.DateTimeFormat("en-PH", {
  dateStyle: "medium", timeStyle: "short", timeZone: "Asia/Manila",
});

type Result = { state: keyof typeof states; reason: string; deadline: string; fields: string[] };
type Reply = { reading_id?: unknown; state?: unknown; reason?: unknown; deadline?: unknown; eligible_fields?: unknown };

function decode(reply: Reply | null, readingId: string): Result {
  if (!reply || reply.reading_id !== readingId || typeof reply.state !== "string" ||
      !Object.hasOwn(states, reply.state) || typeof reply.reason !== "string" ||
      typeof reply.deadline !== "string" || !Number.isFinite(Date.parse(reply.deadline)) ||
      !Array.isArray(reply.eligible_fields)) throw new Error("Invalid decision");
  return {
    state: reply.state as keyof typeof states, reason: reply.reason, deadline: reply.deadline,
    fields: [...new Set(reply.eligible_fields.flatMap(field =>
      typeof field === "string" && Object.hasOwn(metricLabels, field) ? [metricLabels[field]!] : []))],
  };
}

export function Decision({ scope, readingId, accessToken }: {
  scope: QueueScope; readingId: string; accessToken(): Promise<string | null>;
}) {
  const active = useRef<AbortController | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [loading, setLoading] = useState(false);
  const [unavailable, setUnavailable] = useState(false);
  const [decision, setDecision] = useState<Result | null>(null);
  useEffect(() => () => {
    active.current?.abort();
    active.current = null;
  }, []);

  async function load() {
    if (active.current) return;
    const controller = new AbortController();
    const { signal } = controller;
    active.current = controller;
    const timeout = setTimeout(() => controller.abort(), 15_000);
    setLoading(true);
    setUnavailable(false);
    setDecision(null);
    try {
      const token = await accessToken();
      if (!token || signal.aborted) throw new Error("Decision unavailable");
      const response = await fetch(scope.origin + "/v1/me/decisions?reading_id=" + encodeURIComponent(readingId), {
        credentials: "omit", redirect: "error", signal, headers: { Authorization: "Bearer " + token },
      });
      if (response.status === 404) return;
      if (!response.ok) throw new Error("Decision unavailable");
      const next = decode(await response.json(), readingId);
      if (active.current === controller && !signal.aborted) setDecision(next);
    } catch {
      if (active.current === controller) setUnavailable(true);
    } finally {
      clearTimeout(timeout);
      if (active.current === controller) {
        active.current = null;
        setLoading(false);
      }
    }
  }

  function toggle() {
    if (expanded) {
      active.current?.abort();
      active.current = null;
      setExpanded(false);
      return;
    }
    setExpanded(true);
    void load();
  }

  const reason = decision && Object.hasOwn(reasons, decision.reason) && reasons[decision.reason];
  return (
    <View>
      <Pressable accessibilityRole="button" accessibilityState={{ expanded }} onPress={toggle} style={s.action}>
        <Text style={s.link}>{expanded ? "Hide verification" : "View verification"}</Text>
      </Pressable>
      {expanded && (
        <View accessibilityLiveRegion="polite" style={s.details}>
          {loading ? <Text style={s.body}>Checking verification…</Text> : unavailable ? (
            <Pressable accessibilityRole="button" onPress={() => load()} style={s.action}>
              <Text style={s.link}>Verification unavailable. Try again</Text>
            </Pressable>
          ) : !decision ? <Text style={s.body}>Waiting for the first verification check.</Text> : (
            <>
              <Text style={s.status}>{states[decision.state]}</Text>
              {reason && <Text style={s.body}>{reason}</Text>}
              <Text style={s.body}>Review deadline {manilaTime.format(new Date(decision.deadline))} Manila time</Text>
              {decision.fields.length > 0 && <Text style={s.body}>Verified fields · {decision.fields.join(", ")}</Text>}
            </>
          )}
        </View>
      )}
    </View>
  );
}

const s = StyleSheet.create({
  action: { justifyContent: "center", minHeight: 44 },
  link: { fontSize: 16, color: "#005646", fontWeight: "700" },
  status: { fontSize: 16, color: "#123632", fontWeight: "700" },
  details: { padding: 12, gap: 4, borderRadius: 12, backgroundColor: "#E6EDEA" },
  body: { color: "#35564F", fontSize: 16, lineHeight: 23 },
});
