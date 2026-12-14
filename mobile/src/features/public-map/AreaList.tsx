import { useState } from "react";
import { Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import type { MapArea, MapCell, MapMetric } from "../../api";
import { metricInfo, serviceKeys } from "./Legend";

export function visible(cell: MapCell | undefined): cell is MapCell {
  return cell != null && cell.selected.value != null && cell.selected.evidence !== "insufficient_data";
}

export function AreaList({ areas, active, rows, metric, selected, onArea, onCell }: {
  areas: MapArea[]; active?: string; rows?: MapCell[]; metric: MapMetric; selected?: string;
  onArea: (area: string) => void; onCell: (cell: string) => void;
}) {
  const [search, setSearch] = useState("");
  const query = search.trim().toLowerCase();
  const results = areas.filter(area => area.label.toLowerCase().includes(query) || area.area.includes(query));
  const byCell = new Map(rows?.map(row => [row.cell, row]));
  return (
    <View style={{ gap: 6 }}>
      <Text accessibilityRole="header">Pilot areas</Text>
      <TextInput style={styles.search} accessibilityLabel="Search by city or area"
        placeholder="Search by city or area" value={search} onChangeText={setSearch} />
      {!results.length && <Text>No matching pilot areas.</Text>}
      {results.map(area => (
        <View key={area.area}>
          <Pressable style={styles.row} accessibilityRole="button"
            accessibilityState={{ selected: area.area === active }} onPress={() => onArea(area.area)}>
            <Text style={styles.title}>{area.label}</Text>
          </Pressable>
          {area.area === active && rows && area.cells.map((cell, index) => {
            const row = byCell.get(cell);
            const status = visible(row) && row.selected.status ? ` · ${serviceKeys[row.selected.status].label}` : "";
            const value = visible(row)
              ? `${row.selected.value} ${metricInfo[metric].unit}${status}`
              : "Insufficient evidence";
            return (
              <Pressable key={cell} style={[styles.row, styles.cell]} accessibilityRole="button"
                accessibilityState={{ selected: selected === cell }} onPress={() => onCell(cell)}>
                <Text>Cell {index + 1} · {value}</Text>
              </Pressable>
            );
          })}
        </View>
      ))}
    </View>
  );
}

const styles = StyleSheet.create({
  search: { minHeight: 48, paddingHorizontal: 12, borderWidth: 1, borderColor: "#879C96", borderRadius: 8 },
  row: { minHeight: 44, justifyContent: "center" },
  title: { color: "#005646", fontWeight: "600" },
  cell: { paddingLeft: 16 },
});
