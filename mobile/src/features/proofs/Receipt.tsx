import { useEffect, useRef, useState } from "react";
import { Alert, Pressable, Share, StyleSheet, Text, View } from "react-native";
import { checkChain, type Proof } from "./verify";

const messages = {
  waiting: "Waiting for the next daily proof batch.",
  submitted: "Submitted to the registry. Waiting for confirmation.",
  delayed: "Registry confirmation delayed. Try again later.",
  pending: "The network has not confirmed this block yet.",
  unconfigured: "Independent registry verification is unavailable in this build.",
  invalid: "Receipt could not be verified. Check the reading and try again.",
  unavailable: "No receipt available. Only verified readings within 30 days have receipts.",
  offline: "Couldn’t reach the service or registry. Try again.",
  checking: "Checking receipt…",
  verified: "Receipt verified",
};

type Props = { origin: string; readingId: string; digest: string; accessToken(): Promise<string | null> };

export function Receipt({ origin, readingId, digest, accessToken }: Props) {
  const active = useRef<AbortController | null>(null);
  const [status, setStatus] = useState<keyof typeof messages>();
  const [proof, setProof] = useState<Proof>();
  useEffect(() => () => {
    active.current?.abort();
    active.current = null;
  }, []);

  async function check() {
    if (active.current) return;
    setProof(undefined);
    setStatus("checking");
    const controller = new AbortController();
    active.current = controller;
    const { signal } = controller;
    const timeout = setTimeout(() => controller.abort(), 20000);
    try {
      const token = await accessToken();
      if (!token || signal.aborted) throw new Error();
      const response = await fetch(origin + "/v1/me/receipts/" + encodeURIComponent(readingId), {
        headers: { Authorization: "Bearer " + token }, redirect: "error", credentials: "omit", signal,
      });
      if (signal.aborted) throw new Error();
      if (response.status === 404) return setStatus("unavailable");
      if (!response.ok) throw new Error();
      const data = JSON.parse(await response.text());
      if (signal.aborted) throw new Error();
      if (["waiting", "submitted", "delayed"].includes(data?.status)) return setStatus(data.status);
      const result = await checkChain(data, readingId, digest, signal);
      if (signal.aborted) throw new Error();
      if (result === "verified") setProof(data);
      setStatus(result);
    } catch {
      if (active.current === controller) setStatus("offline");
    } finally {
      clearTimeout(timeout);
      if (active.current === controller) active.current = null;
    }
  }

  function exportProof() {
    Alert.alert("Share private receipt?", "This includes your location cell, reading time and installation ID. Only share it with someone you trust.", [
      { text: "Cancel", style: "cancel" },
      { text: "Share", onPress: () => {
        void Share.share({ message: JSON.stringify(proof) }).catch(() => Alert.alert("Couldn’t share receipt"));
      } },
    ]);
  }

  return (
    <View>
      <Pressable accessibilityRole="button" disabled={status === "checking"} style={s.action} onPress={check}>
        <Text style={s.link}>{status ? "Check again" : "Check receipt"}</Text>
      </Pressable>
      {status && <View style={s.panel} accessibilityLiveRegion="polite">
        <Text style={s.body}>{messages[status]}</Text>
        {proof && <>
          <Text style={s.body}>Local test network · Block {proof.block_number} · {proof.finality_method === "finalized" ? "Finalized" : "Provisional, 12 blocks"}</Text>
          <Text style={s.body}>Sharing this receipt can reveal your location.</Text>
          <Pressable accessibilityRole="button" style={s.action} onPress={exportProof}>
            <Text style={s.link}>Export receipt</Text>
          </Pressable>
        </>}
      </View>}
    </View>
  );
}

const s = StyleSheet.create({
  action: { minHeight: 44, justifyContent: "center" },
  link: { fontSize: 16, fontWeight: "700", color: "#005646" },
  panel: { padding: 12, gap: 6, backgroundColor: "#E6EDEA", borderRadius: 12 },
  body: { color: "#123632", fontSize: 16, lineHeight: 23 },
});
