import { useState } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import type { MapCatalog, MapFilters, MapMetric } from "../../api";
import { metricInfo } from "./Legend";

type Choice = readonly [string, string];

export function Choices({ label, value, options, change }: {
  label: string; value: string; options: Choice[]; change: (value: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const active = options.find(([key]) => key === value)?.[1];
  return (
    <View>
      <Pressable style={styles.button} accessibilityRole="button" accessibilityState={{ expanded: open }}
        onPress={() => setOpen(previous => !previous)}>
        <Text style={styles.label}>{label} · {active}</Text>
      </Pressable>
      {open && options.map(([key, title]) => (
        <Pressable key={key} style={styles.option} accessibilityRole="button"
          accessibilityState={{ selected: value === key }} onPress={() => { change(key); setOpen(false); }}>
          <Text>{title}</Text>
        </Pressable>
      ))}
    </View>
  );
}

export function Filters({ catalog, filters, change, reset }: {
  catalog: MapCatalog;
  filters: MapFilters;
  change: (patch: Partial<MapFilters>) => void;
  reset: () => void;
}) {
  return (
    <View accessibilityLabel="Coverage filters">
      <Choices label="Carrier" value={filters.carrier} options={catalog.carriers.map(value => [value, value])}
        change={carrier => change({ carrier })} />
      <Choices label="Week" value={filters.week} options={catalog.releases.map(({ week }) => [week, week])}
        change={week => change({ week })} />
      <Choices label="Time band (Manila)" value={filters.band ?? ""} options={[
        ["", "All bands"], ["0", "00:00–06:00"], ["1", "06:00–12:00"],
        ["2", "12:00–18:00"], ["3", "18:00–00:00"],
      ]} change={band => change({ band: band || undefined })} />
      <Choices label="Context" value={filters.context ?? ""} options={[
        ["", "All contexts"], ["indoor", "Indoor"], ["outdoor", "Outdoor"], ["unknown", "Unknown"],
      ]} change={context => change({ context: context || undefined })} />
      <Choices label="Metric" value={filters.metric} options={Object.entries(metricInfo).map(
        ([key, metric]) => [key, `${metric.label} (${metric.unit})`],
      )} change={metric => change({ metric: metric as MapMetric })} />
      <Pressable style={styles.button} accessibilityRole="button" onPress={reset}>
        <Text style={styles.label}>Reset filters</Text>
      </Pressable>
    </View>
  );
}

const styles = StyleSheet.create({
  button: { minHeight: 44, justifyContent: "center" },
  option: { minHeight: 44, justifyContent: "center", paddingLeft: 16 },
  label: { fontSize: 16, fontWeight: "600", color: "#005646" },
});
