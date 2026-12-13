import { Text, View } from "react-native";
import type { MapCell, MapMetric } from "../../api";

export const metricInfo = {
  service: { label: "Service failures", unit: "%", stops: [] },
  download: { label: "Download speed", unit: "Mbps", stops: [5, 25] },
  upload: { label: "Upload speed", unit: "Mbps", stops: [2, 10] },
  latency: { label: "Latency", unit: "ms", stops: [50, 150] },
  lte_rsrp: { label: "LTE RSRP", unit: "dBm", stops: [-110, -95] },
  nr_ss_rsrp: { label: "NR SS-RSRP", unit: "dBm", stops: [-110, -95] },
} as const;

export const serviceKeys = {
  observed_dead_zone: { color: "#B73836", label: "Observed dead zone (hatching)" },
  intermittent: { color: "#E4A735", label: "Intermittent (stripes)" },
  mostly_available: { color: "#177968", label: "Mostly available (solid)" },
};

export function cellStyle(cell: MapCell | undefined, metric: MapMetric) {
  const value = cell?.selected.value;
  if (value == null || cell?.selected.evidence === "insufficient_data") {
    return { color: "#888D91", label: "?", pattern: "" };
  }
  const status = cell?.selected.status;
  if (metric === "service") {
    if (!status) return { color: "#888D91", label: "?", pattern: "" };
    return {
      color: serviceKeys[status].color,
      label: status === "observed_dead_zone" ? "×" : status === "intermittent" ? "≈" : "✓",
      pattern: status === "mostly_available" ? "" : status,
    };
  }
  const [low, high] = metricInfo[metric].stops;
  return {
    color: value < low ? "#CCE6F3" : value < high ? "#72B4D6" : "#225B91",
    label: String(value),
    pattern: "",
  };
}

export function Legend({ carrier, week, metric }: { carrier: string; week: string; metric: MapMetric }) {
  const { label, unit, stops } = metricInfo[metric];
  return (
    <View accessibilityLabel="Map legend">
      <Text accessibilityRole="header">{carrier} · Week of {week} · {label} ({unit})</Text>
      {metric === "service" ? Object.values(serviceKeys).map(key => (
        <Text key={key.label}><Text style={{ color: key.color }}>■ </Text>{key.label}</Text>
      )) : (
        <Text>Light &lt; {stops[0]} · Medium {stops[0]} to &lt; {stops[1]} · Dark ≥ {stops[1]} {unit}</Text>
      )}
      <Text>? Insufficient evidence (gray) · Outside pilot (no overlay)</Text>
    </View>
  );
}
