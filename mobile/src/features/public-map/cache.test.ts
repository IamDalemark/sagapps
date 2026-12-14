import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import * as SQLite from "expo-sqlite";
import { createElement } from "react";
import * as api from "../../api";
import Guest from "../../app/index";
import {
  cachedReleaseIds,
  formatCacheAge,
  readCachedCatalog,
  readCachedSnapshot,
  saveCatalog,
  saveSnapshot,
} from "./cache";

jest.mock("expo-sqlite", () => ({
  openDatabaseAsync: jest.fn(),
  deleteDatabaseAsync: jest.fn(),
}));
jest.mock("@rnmapbox/maps", () => ({
  setAccessToken: jest.fn().mockResolvedValue("pk.example.signature"),
  setTelemetryEnabled: jest.fn(),
  MapView: jest.requireActual("react-native").View,
  Camera: () => null,
  ShapeSource: () => null,
  Images: () => null,
  FillLayer: () => null,
  LineLayer: () => null,
  SymbolLayer: () => null,
  CircleLayer: () => null,
}));
jest.mock("expo-location", () => ({ requestForegroundPermissionsAsync: jest.fn() }));
jest.mock("../identity/Session", () => ({ useSession: () => ({ signedIn: false }) }));
jest.mock("../../components/RadioCheck", () => ({ RadioCheck: () => null }));

type SnapshotRow = {
  filter_key: string;
  release_id: string;
  area: string;
  week: string;
  cached_at: number;
  filters_json: string;
  snapshot_json: string;
};

const cell = "886875202bfffff";
const areaId = "876875202ffffff";
const area = { area: areaId, label: "Iloilo pilot", center: [10.7, 122.55] as [number, number], cells: [cell] };

let snapshotsTable: Map<string, SnapshotRow>;
let catalogRow: { cached_at: number; catalog_json: string } | null;

function installSqliteMock() {
  snapshotsTable = new Map();
  catalogRow = null;
  const db = {
    execAsync: jest.fn().mockResolvedValue(undefined),
    closeAsync: jest.fn().mockResolvedValue(undefined),
    runAsync: jest.fn(async (sql: string, ...args: unknown[]) => {
      if (sql.includes("INSERT OR REPLACE INTO map_snapshots")) {
        const [filter_key, release_id, rowArea, week, cached_at, filters_json, snapshot_json] = args as [
          string, string, string, string, number, string, string,
        ];
        snapshotsTable.set(filter_key, {
          filter_key,
          release_id,
          area: rowArea,
          week,
          cached_at,
          filters_json,
          snapshot_json,
        });
      } else if (sql.includes("DELETE FROM map_snapshots WHERE release_id = ?")) {
        const releaseId = args[0] as string;
        for (const [key, row] of snapshotsTable.entries()) {
          if (row.release_id === releaseId) snapshotsTable.delete(key);
        }
      } else if (sql.includes("INSERT OR REPLACE INTO map_catalog")) {
        const [cached_at, catalog_json] = args as [number, string];
        catalogRow = { cached_at, catalog_json };
      }
    }),
    getAllAsync: jest.fn(async (sql: string) => {
      if (sql.includes("GROUP BY release_id")) {
        const byRelease = new Map<string, { cachedAt: number; week: string }>();
        for (const row of snapshotsTable.values()) {
          const prev = byRelease.get(row.release_id);
          if (!prev || row.cached_at > prev.cachedAt) {
            byRelease.set(row.release_id, { cachedAt: row.cached_at, week: row.week });
          }
        }
        return [...byRelease.entries()]
          .sort((a, b) => b[1].cachedAt - a[1].cachedAt || b[1].week.localeCompare(a[1].week))
          .map(([release_id]) => ({ release_id }));
      }
      return [];
    }),
    getFirstAsync: jest.fn(async (sql: string, ...args: unknown[]) => {
      if (sql.includes("FROM map_snapshots WHERE filter_key = ?")) {
        return snapshotsTable.get(args[0] as string) ?? null;
      }
      if (sql.includes("FROM map_snapshots WHERE area = ?")) {
        const rows = [...snapshotsTable.values()]
          .filter(row => row.area === args[0])
          .sort((a, b) => b.cached_at - a.cached_at);
        return rows[0] ?? null;
      }
      if (sql.includes("FROM map_snapshots ORDER BY cached_at DESC")) {
        const rows = [...snapshotsTable.values()].sort((a, b) => b.cached_at - a.cached_at);
        return rows[0] ?? null;
      }
      if (sql.includes("FROM map_catalog")) {
        return catalogRow;
      }
      return null;
    }),
  };
  jest.mocked(SQLite.openDatabaseAsync).mockResolvedValue(db as unknown as SQLite.SQLiteDatabase);
}

beforeEach(() => {
  installSqliteMock();
});

test("caches at most two public releases and strips any private or offer attributes", async () => {
  const makeSnap = (id: string, week: string) => ({
    cells: [{
      cell,
      selected: { value: 100, count: 5, unit: "percent", evidence: "sufficient_evidence", status: "observed_dead_zone" },
    }],
    week,
    unit: "percent",
    method: "visible-slices-v1",
    limitations: [],
    release: { id, week, generated_at: `${week}T00:00:00Z` },
    account_id: "secret-account",
    offer_roster: ["user-1"],
  }) as unknown as api.MapSnapshot;

  await saveSnapshot({ area: areaId, carrier: "Globe", week: "2026-11-23", metric: "service" }, makeSnap("rel-1", "2026-11-23"), 1000);
  await saveSnapshot({ area: areaId, carrier: "Smart", week: "2026-11-23", metric: "service" }, makeSnap("rel-1", "2026-11-23"), 1100);
  await saveSnapshot({ area: areaId, carrier: "Globe", week: "2026-11-30", metric: "service" }, makeSnap("rel-2", "2026-11-30"), 2000);
  await saveSnapshot({ area: areaId, carrier: "Globe", week: "2026-12-07", metric: "service" }, makeSnap("rel-3", "2026-12-07"), 3000);

  expect(await cachedReleaseIds()).toEqual(["rel-3", "rel-2"]);
  expect(await readCachedSnapshot({ area: areaId, carrier: "Globe", week: "2026-11-23", metric: "service" })).toBeNull();
  const cached = await readCachedSnapshot({ area: areaId, carrier: "Globe", week: "2026-12-07", metric: "service" });
  expect(cached?.snapshot.release.id).toBe("rel-3");
  expect(JSON.stringify(cached)).not.toContain("secret-account");
  expect(JSON.stringify(cached)).not.toContain("offer_roster");

  await saveCatalog({
    areas: [area],
    carriers: ["Globe", "Smart"],
    latest_week: "2026-12-07",
    releases: [
      { id: "rel-3", week: "2026-12-07", generated_at: "2026-12-07T00:00:00Z" },
      { id: "rel-2", week: "2026-11-30", generated_at: "2026-11-30T00:00:00Z" },
      { id: "rel-1", week: "2026-11-23", generated_at: "2026-11-23T00:00:00Z" },
    ],
  }, 3000);
  const savedCatalog = await readCachedCatalog();
  expect(savedCatalog?.catalog.releases).toHaveLength(2);
  expect(formatCacheAge(1000, 1000 + 5 * 60_000)).toBe("5 min ago");
});

test("a delayed response cannot replace newer filters", async () => {
  jest.spyOn(api, "publicConfig").mockReturnValue(null);
  jest.spyOn(api, "mapCatalog").mockResolvedValue({
    areas: [area],
    carriers: ["Globe", "Smart"],
    latest_week: "2026-12-07",
    releases: [{ id: "rel-3", week: "2026-12-07", generated_at: "2026-12-07T00:00:00Z" }],
  });

  let resolveGlobe!: (value: api.MapSnapshot) => void;
  jest.spyOn(api, "mapCells").mockImplementation(filters => {
    if (filters.carrier === "Globe") {
      return new Promise<api.MapSnapshot>(resolve => {
        resolveGlobe = resolve;
      });
    }
    return Promise.resolve({
      cells: [{
        cell,
        selected: { value: 12, count: 6, unit: "percent", evidence: "sufficient_evidence", status: "mostly_available" },
      }],
      week: filters.week,
      unit: "percent",
      method: "visible-slices-v1",
      limitations: [],
      release: { id: "rel-3", week: filters.week, generated_at: "2026-12-07T00:00:00Z" },
    });
  });

  render(createElement(Guest));
  const carrierButton = await screen.findByText("Carrier · Globe");
  fireEvent.press(carrierButton);
  fireEvent.press(screen.getByRole("button", { name: "Smart" }));

  expect(await screen.findByText(/Cell 1 · 12 % · Mostly available/)).toBeVisible();

  await act(async () => {
    resolveGlobe({
      cells: [{
        cell,
        selected: { value: 95, count: 6, unit: "percent", evidence: "sufficient_evidence", status: "observed_dead_zone" },
      }],
      week: "2026-12-07",
      unit: "percent",
      method: "visible-slices-v1",
      limitations: [],
      release: { id: "rel-3", week: "2026-12-07", generated_at: "2026-12-07T00:00:00Z" },
    });
  });

  expect(screen.getByText(/Cell 1 · 12 % · Mostly available/)).toBeVisible();
  expect(screen.queryByText(/95 %/)).toBeNull();
  expect(screen.getByText(/Smart · Week of 2026-12-07/)).toBeVisible();
});

test("shows cached age, accessible list on tile failure, retry, and hides stale offers offline", async () => {
  const baseTime = Date.UTC(2026, 11, 13, 12, 0, 0);
  jest.spyOn(Date, "now").mockReturnValue(baseTime);

  const cachedSnap: api.MapSnapshot = {
    cells: [{
      cell,
      selected: { value: 100, count: 5, unit: "percent", evidence: "limited_evidence", status: "observed_dead_zone" },
    }],
    week: "2026-12-07",
    unit: "percent",
    method: "visible-slices-v1",
    limitations: [],
    release: { id: "rel-3", week: "2026-12-07", generated_at: "2026-12-10T00:00:00Z" },
  };
  await saveCatalog({
    areas: [area],
    carriers: ["Globe", "Smart"],
    latest_week: "2026-12-07",
    releases: [{ id: "rel-3", week: "2026-12-07", generated_at: "2026-12-10T00:00:00Z" }],
  }, baseTime);
  await saveSnapshot({ area: areaId, carrier: "Globe", week: "2026-12-07", metric: "service" }, cachedSnap, baseTime);

  jest.spyOn(Date, "now").mockReturnValue(baseTime + 5 * 60_000);
  jest.spyOn(api, "publicConfig").mockReturnValue({
    origin: "https://service.example",
    publicToken: "pk.example.signature",
  });
  jest.spyOn(api, "checkService").mockResolvedValue(true);
  jest.spyOn(api, "mapCatalog").mockRejectedValue(new Error("offline"));
  jest.spyOn(api, "mapCells").mockRejectedValue(new Error("offline"));
  const offersSpy = jest.spyOn(api, "publicOffers").mockResolvedValue([{
    id: "offer-1",
    cell,
    area: areaId,
    carrier: "Globe",
    policy_version: "v1",
    bonus_sgp: "2.000000",
    base_sgp: "1.000000",
    eligible_modalities: ["manual"],
    starts_at: "2026-12-07T00:00:00Z",
    ends_at: "2026-12-20T00:00:00Z",
    terms: "Roster frozen at opening.",
  }]);

  render(createElement(Guest));

  expect(await screen.findByText("Offline snapshot · Published 2026-12-10 UTC")).toBeVisible();
  expect(screen.getByText("Cached 5 min ago")).toBeVisible();
  expect(screen.getByRole("button", { name: "Retry coverage" })).toBeVisible();
  expect(screen.getByText(/Cell 1 · 100 % · Observed dead zone/)).toBeVisible();

  // Simulate Mapbox tile loading failure; accessible area list stays available.
  const basemap = await screen.findByTestId("basemap");
  fireEvent(basemap, "mapLoadingError");
  expect(await screen.findByText("Map tiles unavailable. Use the accessible area list below.")).toBeVisible();
  expect(screen.getByText(/Cell 1 · 100 % · Observed dead zone/)).toBeVisible();

  // Toggling Gap opportunities while offline hides stale offers and makes no offers call.
  fireEvent.press(screen.getByRole("switch"));
  expect(screen.getByText("Sampling offers are hidden while offline.")).toBeVisible();
  expect(offersSpy).not.toHaveBeenCalled();

  // Retrying coverage while still offline preserves the cached snapshot without overwriting with an outage.
  fireEvent.press(screen.getByRole("button", { name: "Retry coverage" }));
  await waitFor(() => expect(api.mapCatalog).toHaveBeenCalledTimes(2));
  expect(screen.getByText("Offline snapshot · Published 2026-12-10 UTC")).toBeVisible();
  expect(screen.getByText(/Cell 1 · 100 % · Observed dead zone/)).toBeVisible();
});
