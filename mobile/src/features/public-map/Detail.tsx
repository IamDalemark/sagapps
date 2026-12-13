import { useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import type { MapCell, MapFilters, MapSnapshot } from "../../api";
import { visible } from "./AreaList";
import { Choices } from "./Filters";
import { metricInfo, serviceKeys } from "./Legend";
import { useMapSnapshot } from "./useMapData";

function Reading({ cell, carrier, filters }: { cell?: MapCell; carrier: string; filters: MapFilters }) {
  const { unit } = metricInfo[filters.metric];
  if (!visible(cell)) return <Text>{carrier} · Insufficient evidence</Text>;
  const { value, status, evidence, count } = cell.selected;
  return (
    <View style={{ flex: 1, gap: 4 }}>
      <Text style={styles.heading}>{carrier}</Text>
      <Text>{value} {unit}</Text>
      {status && <Text>{serviceKeys[status].label}</Text>}
      <Text>{evidence === "limited_evidence" ? "Limited evidence" : "Sufficient evidence"}</Text>
      {count != null && <Text>{count} observations across slices</Text>}
    </View>
  );
}

const bands = ["00:00–06:00", "06:00–12:00", "12:00–18:00", "18:00–00:00"];

export function Detail({ label, cell, filters, snapshot, carriers, comparison, compare, close }: {
  label: string; cell: string; filters: MapFilters; snapshot: MapSnapshot;
  carriers: string[]; comparison: string; compare: (carrier: string) => void; close: () => void;
}) {
  const [method, setMethod] = useState(false);
  const otherCarrier = comparison !== filters.carrier ? comparison : "";
  const primary = snapshot.cells.find(row => row.cell === cell);
  const secondary = useMapSnapshot(otherCarrier ? { ...filters, carrier: otherCarrier } : null);
  const other = secondary.data?.cells.find(row => row.cell === cell);
  const comparable = visible(primary) && visible(other) && secondary.data?.release.id === snapshot.release.id;
  return (
    <View style={styles.detail}>
      <Text accessibilityRole="header" style={styles.heading}>{label}</Text>
      <Text>{metricInfo[filters.metric].label} ({metricInfo[filters.metric].unit}) · Week of {filters.week}</Text>
      <Text>{filters.band == null ? "All bands" : bands[Number(filters.band)] + " Manila"}
        {" · "}{filters.context ?? "All contexts"}</Text>
      <Text>Published {snapshot.release.generated_at.slice(0, 10)} UTC</Text>
      {comparable ? (
        <View style={styles.comparison}>
          <Reading carrier={filters.carrier} cell={primary} filters={filters} />
          <Reading carrier={otherCarrier} cell={other} filters={filters} />
        </View>
      ) : <Reading carrier={filters.carrier} cell={primary} filters={filters} />}
      <Choices label="Compare carrier" value={otherCarrier} options={[
        ["", "Off"], ...carriers.filter(carrier => carrier !== filters.carrier).map(carrier => [carrier, carrier] as const),
      ]} change={compare} />
      {otherCarrier && !comparable && (secondary.failed ? (
        <Pressable accessibilityRole="button" onPress={secondary.retry}><Text>Comparison unavailable. Try again</Text></Pressable>
      ) : <Text accessibilityLiveRegion="polite">{secondary.data
        ? "Comparable evidence is unavailable for this cell and filter."
        : "Loading comparison…"}</Text>)}
      <Pressable accessibilityRole="button" accessibilityState={{ expanded: method }} onPress={() => setMethod(!method)}>
        <Text style={styles.link}>Coverage methodology</Text>
      </Pressable>
      {method && <View>
        <Text>{snapshot.method}</Text>
        <Text>Service uses summed failures over summed observations. Other metrics use the median of visible slice medians.</Text>
        {snapshot.limitations.map(limit => <Text key={limit}>{limit}</Text>)}
      </View>}
      <Pressable accessibilityRole="button" onPress={close}><Text style={styles.link}>Close cell details</Text></Pressable>
    </View>
  );
}

const styles = StyleSheet.create({
  detail: { gap: 8, padding: 16, borderRadius: 12, backgroundColor: "#E6EDEA" },
  heading: { color: "#123632", fontWeight: "700", fontSize: 16 },
  comparison: { flexDirection: "row", gap: 12 },
  link: { paddingVertical: 12, color: "#005646", fontWeight: "700" },
});
