import { useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { diagnoseRadio, type RadioDiagnostic } from "../../modules/radio";

const labels: Record<RadioDiagnostic["state"], string> = {
  unavailable: "Radio unavailable",
  airplane_mode: "Airplane mode",
  data_disabled: "Mobile data off",
  roaming: "Roaming",
  out_of_service: "Out of service",
  unknown_signal: "Signal unknown",
  available: "Signal available",
};

export function RadioCheck() {
  const [result, setResult] = useState("");
  const [busy, setBusy] = useState(false);

  async function check() {
    setBusy(true);
    setResult("");
    try {
      const { state, route, radio, signalDbm } = await diagnoseRadio();
      const strength = signalDbm == null ? null : `${signalDbm} dBm`;
      setResult([labels[state], route, radio, strength].filter(Boolean).join(" · "));
    } finally {
      setBusy(false);
    }
  }

  return (
    <View>
      <Pressable accessibilityRole="button" onPress={check} disabled={busy} style={styles.button}>
        <Text style={styles.label}>{busy ? "Checking…" : "Check radio"}</Text>
      </Pressable>
      {result ? <Text style={styles.result} accessibilityLiveRegion="polite">{result}</Text> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  button: { minHeight: 48, alignSelf: "flex-start", justifyContent: "center" },
  label: { fontSize: 16, color: "#005646", fontWeight: "700" },
  result: { color: "#425C57", fontSize: 16, lineHeight: 23 },
});
