import { render, screen } from "@testing-library/react-native";
import { cellPolygons } from "./Overlay";
import { Legend } from "./Legend";

jest.mock("@rnmapbox/maps", () => ({}));

test("paints only pilot H3 cells and distinguishes reported gaps from unknown data", () => {
  const gap = "886875202bfffff";
  const unknown = "8868752007fffff";
  const outside = "8868752039fffff";
  const selected = { value: 100, count: 5, unit: "percent", evidence: "limited_evidence",
    status: "observed_dead_zone" } as const;
  const shape = cellPolygons([gap, unknown], [{ cell: gap, selected }, { cell: outside, selected }], "service");
  expect(shape.features.map(feature => feature.id)).toEqual([gap, unknown]);
  const ring = shape.features[0]!.geometry.coordinates[0]!;
  expect(ring[0]).toEqual(ring.at(-1));
  expect(ring[0]![0]).toBeGreaterThan(120);
  expect(shape.features[0]!.properties?.pattern).toBe("observed_dead_zone");
  expect(shape.features[1]!.properties?.label).toBe("?");
  render(<Legend carrier="Globe" week="2026-12-07" metric="service" />);
  expect(screen.getByText("Globe · Week of 2026-12-07 · Service failures (%)")).toBeTruthy();
  expect(screen.getByText(/Outside pilot/)).toBeTruthy();
});
