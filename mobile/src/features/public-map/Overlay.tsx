import Mapbox from "@rnmapbox/maps";
import { Pressable, StyleSheet, Text, View } from "react-native";
import { pilotCellBoundary } from "../../boundaries";
import type { FeatureCollection, Polygon } from "geojson";
import type { MapCell, MapMetric } from "../../api";
import { formatCacheAge } from "./cache";
import { cellStyle } from "./Legend";

export function cellPolygons(roster: string[], rows: MapCell[], metric: MapMetric): FeatureCollection<Polygon> {
  const byCell = new Map(rows.map(row => [row.cell, row]));
  return {
    type: "FeatureCollection",
    features: roster.map(cell => ({
      type: "Feature",
      id: cell,
      properties: { cell, ...cellStyle(byCell.get(cell), metric) },
      geometry: { type: "Polygon", coordinates: [pilotCellBoundary(cell)] },
    })),
  };
}

export function Overlay({ shape, onSelect, offline = false }: {
  shape: FeatureCollection<Polygon>;
  onSelect: (cell: string) => void;
  offline?: boolean;
}) {
  return (
    <Mapbox.ShapeSource id="coverage-cells" shape={shape} onPress={event => {
      const cell = event.features[0]?.properties?.cell;
      if (typeof cell === "string") onSelect(cell);
    }}>
      <Mapbox.Images images={{
        observed_dead_zone: require("./hatch.png"),
        intermittent: require("./stripe.png"),
      }} />
      <Mapbox.FillLayer id="coverage-fill" style={{
        fillColor: ["get", "color"],
        fillOpacity: offline ? 0.65 : 0.8,
      }} />
      <Mapbox.FillLayer id="coverage-pattern" filter={["!=", ["get", "pattern"], ""]}
        style={{ fillPattern: ["get", "pattern"] }} />
      <Mapbox.LineLayer id="coverage-outline" style={{ lineColor: "#27413D", lineWidth: 1 }} />
      <Mapbox.SymbolLayer id="coverage-label" style={{
        textField: ["get", "label"], textColor: "#132624", textHaloColor: "#FFF", textHaloWidth: 1.5,
      }} />
    </Mapbox.ShapeSource>
  );
}

export function OverlayStatus({
  offline,
  cachedAt,
  publishedAt,
  tilesFailed,
  onRetry,
}: {
  offline: boolean;
  cachedAt?: number;
  publishedAt?: string;
  tilesFailed: boolean;
  onRetry?: () => void;
}) {
  if (!offline && !tilesFailed) return null;
  const age = cachedAt != null ? formatCacheAge(cachedAt) : null;
  return (
    <View style={styles.banner} accessibilityLiveRegion="polite">
      {offline && (
        <Text style={styles.heading}>
          Offline snapshot{publishedAt ? ` · Published ${publishedAt.slice(0, 10)} UTC` : ""}
        </Text>
      )}
      {age && <Text style={styles.body}>Cached {age}</Text>}
      {tilesFailed && (
        <Text style={styles.body}>Map tiles unavailable. Use the accessible area list below.</Text>
      )}
      {onRetry && (
        <Pressable accessibilityRole="button" onPress={onRetry}>
          <Text style={styles.retry}>Retry coverage</Text>
        </Pressable>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  banner: { padding: 12, borderRadius: 12, backgroundColor: "#E6EDEA", gap: 4 },
  heading: { color: "#123632", fontWeight: "700", fontSize: 15 },
  body: { color: "#425C57", fontSize: 14 },
  retry: { paddingVertical: 8, fontWeight: "700", color: "#005646", fontSize: 15 },
});
