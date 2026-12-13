import Mapbox from "@rnmapbox/maps";
import { pilotCellBoundary } from "../../boundaries";
import type { FeatureCollection, Polygon } from "geojson";
import type { MapCell, MapMetric } from "../../api";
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

export function Overlay({ shape, onSelect }: { shape: FeatureCollection<Polygon>; onSelect: (cell: string) => void }) {
  return (
    <Mapbox.ShapeSource id="coverage-cells" shape={shape} onPress={event => {
      const cell = event.features[0]?.properties?.cell;
      if (typeof cell === "string") onSelect(cell);
    }}>
      <Mapbox.Images images={{
        observed_dead_zone: require("./hatch.png"),
        intermittent: require("./stripe.png"),
      }} />
      <Mapbox.FillLayer id="coverage-fill" style={{ fillColor: ["get", "color"], fillOpacity: 0.8 }} />
      <Mapbox.FillLayer id="coverage-pattern" filter={["!=", ["get", "pattern"], ""]}
        style={{ fillPattern: ["get", "pattern"] }} />
      <Mapbox.LineLayer id="coverage-outline" style={{ lineColor: "#27413D", lineWidth: 1 }} />
      <Mapbox.SymbolLayer id="coverage-label" style={{
        textField: ["get", "label"], textColor: "#132624", textHaloColor: "#FFF", textHaloWidth: 1.5,
      }} />
    </Mapbox.ShapeSource>
  );
}
