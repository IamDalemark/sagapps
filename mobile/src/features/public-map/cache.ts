import * as SQLite from "expo-sqlite";
import type { MapArea, MapCatalog, MapCell, MapFilters, MapRelease, MapSnapshot } from "../../api";

const DATABASE = "sagapps-public-map.db";
const MAX_RELEASES = 2;

export type CachedSnapshot = {
  filters: MapFilters;
  snapshot: MapSnapshot;
  cachedAt: number;
};

export type CachedCatalog = {
  catalog: MapCatalog;
  cachedAt: number;
};

let work: Promise<unknown> = Promise.resolve();

function serialize<T>(operation: () => Promise<T>): Promise<T> {
  const next = work.then(operation);
  work = next.catch(() => undefined);
  return next;
}

export function filterCacheKey(filters: MapFilters): string {
  return JSON.stringify({
    area: filters.area,
    week: filters.week,
    carrier: filters.carrier,
    metric: filters.metric,
    ...(filters.band !== undefined ? { band: filters.band } : {}),
    ...(filters.context !== undefined ? { context: filters.context } : {}),
  });
}

function sanitizeFilters(filters: MapFilters): MapFilters {
  return {
    area: filters.area,
    week: filters.week,
    carrier: filters.carrier,
    metric: filters.metric,
    ...(filters.band !== undefined ? { band: filters.band } : {}),
    ...(filters.context !== undefined ? { context: filters.context } : {}),
  };
}

function sanitizeRelease(release: MapRelease): MapRelease {
  return {
    id: release.id,
    week: release.week,
    generated_at: release.generated_at,
  };
}

function sanitizeCell(cell: MapCell): MapCell {
  return {
    cell: cell.cell,
    selected: {
      value: cell.selected.value,
      count: cell.selected.count,
      unit: cell.selected.unit,
      evidence: cell.selected.evidence,
      status: cell.selected.status,
    },
  };
}

function sanitizeSnapshot(snapshot: MapSnapshot): MapSnapshot {
  return {
    cells: snapshot.cells.map(sanitizeCell),
    week: snapshot.week,
    unit: snapshot.unit,
    method: snapshot.method,
    limitations: [...snapshot.limitations],
    release: sanitizeRelease(snapshot.release),
  };
}

function sanitizeArea(area: MapArea): MapArea {
  return {
    area: area.area,
    label: area.label,
    center: [area.center[0], area.center[1]],
    cells: [...area.cells],
  };
}

function sanitizeCatalog(catalog: MapCatalog): MapCatalog {
  return {
    areas: catalog.areas.map(sanitizeArea),
    carriers: [...catalog.carriers],
    latest_week: catalog.latest_week,
    releases: catalog.releases.slice(0, MAX_RELEASES).map(sanitizeRelease),
  };
}

async function withDb<T>(apply: (db: SQLite.SQLiteDatabase) => Promise<T>, fallback: T): Promise<T> {
  if (typeof SQLite.openDatabaseAsync !== "function") return fallback;
  let db: SQLite.SQLiteDatabase | undefined;
  try {
    db = await SQLite.openDatabaseAsync(DATABASE, { useNewConnection: true });
    if (!db || typeof db.execAsync !== "function") return fallback;
    await db.execAsync(
      "CREATE TABLE IF NOT EXISTS map_snapshots (" +
        "filter_key TEXT PRIMARY KEY, " +
        "release_id TEXT NOT NULL, " +
        "area TEXT NOT NULL, " +
        "week TEXT NOT NULL, " +
        "cached_at INTEGER NOT NULL, " +
        "filters_json TEXT NOT NULL, " +
        "snapshot_json TEXT NOT NULL" +
      ");" +
      "CREATE TABLE IF NOT EXISTS map_catalog (" +
        "id INTEGER PRIMARY KEY CHECK (id = 1), " +
        "cached_at INTEGER NOT NULL, " +
        "catalog_json TEXT NOT NULL" +
      ");",
    );
    return await apply(db);
  } catch {
    return fallback;
  } finally {
    await db?.closeAsync?.().catch(() => undefined);
  }
}

export async function saveSnapshot(
  filters: MapFilters,
  snapshot: MapSnapshot,
  now = Date.now(),
): Promise<void> {
  if (!snapshot.release?.id) return;
  const cleanFilters = sanitizeFilters(filters);
  const cleanSnapshot = sanitizeSnapshot(snapshot);
  const key = filterCacheKey(cleanFilters);
  await serialize(() =>
    withDb(async db => {
      await db.runAsync(
        "INSERT OR REPLACE INTO map_snapshots (filter_key, release_id, area, week, cached_at, filters_json, snapshot_json) VALUES (?, ?, ?, ?, ?, ?, ?)",
        key,
        cleanSnapshot.release.id,
        cleanFilters.area,
        cleanSnapshot.release.week,
        now,
        JSON.stringify(cleanFilters),
        JSON.stringify(cleanSnapshot),
      );
      const releases = await db.getAllAsync<{ release_id: string }>(
        "SELECT release_id FROM map_snapshots GROUP BY release_id ORDER BY MAX(cached_at) DESC, MAX(week) DESC",
      );
      for (const stale of releases.slice(MAX_RELEASES)) {
        await db.runAsync("DELETE FROM map_snapshots WHERE release_id = ?", stale.release_id);
      }
    }, undefined),
  );
}

export async function readCachedSnapshot(filters: MapFilters): Promise<CachedSnapshot | null> {
  const key = filterCacheKey(filters);
  return serialize(() =>
    withDb(async db => {
      const row = await db.getFirstAsync<{
        cached_at: number;
        filters_json: string;
        snapshot_json: string;
      }>(
        "SELECT cached_at, filters_json, snapshot_json FROM map_snapshots WHERE filter_key = ?",
        key,
      );
      if (!row) return null;
      return {
        filters: JSON.parse(row.filters_json) as MapFilters,
        snapshot: JSON.parse(row.snapshot_json) as MapSnapshot,
        cachedAt: row.cached_at,
      };
    }, null),
  );
}

export async function readLatestCachedSnapshot(area?: string): Promise<CachedSnapshot | null> {
  return serialize(() =>
    withDb(async db => {
      const row = area
        ? await db.getFirstAsync<{
            cached_at: number;
            filters_json: string;
            snapshot_json: string;
          }>(
            "SELECT cached_at, filters_json, snapshot_json FROM map_snapshots WHERE area = ? ORDER BY cached_at DESC LIMIT 1",
            area,
          )
        : null;
      const fallbackRow = row ?? await db.getFirstAsync<{
        cached_at: number;
        filters_json: string;
        snapshot_json: string;
      }>("SELECT cached_at, filters_json, snapshot_json FROM map_snapshots ORDER BY cached_at DESC LIMIT 1");
      if (!fallbackRow) return null;
      return {
        filters: JSON.parse(fallbackRow.filters_json) as MapFilters,
        snapshot: JSON.parse(fallbackRow.snapshot_json) as MapSnapshot,
        cachedAt: fallbackRow.cached_at,
      };
    }, null),
  );
}

export async function cachedReleaseIds(): Promise<string[]> {
  return serialize(() =>
    withDb(async db => {
      const rows = await db.getAllAsync<{ release_id: string }>(
        "SELECT release_id FROM map_snapshots GROUP BY release_id ORDER BY MAX(cached_at) DESC",
      );
      return rows.map(row => row.release_id);
    }, []),
  );
}

export async function saveCatalog(catalog: MapCatalog, now = Date.now()): Promise<void> {
  const clean = sanitizeCatalog(catalog);
  await serialize(() =>
    withDb(async db => {
      await db.runAsync(
        "INSERT OR REPLACE INTO map_catalog (id, cached_at, catalog_json) VALUES (1, ?, ?)",
        now,
        JSON.stringify(clean),
      );
    }, undefined),
  );
}

export async function readCachedCatalog(): Promise<CachedCatalog | null> {
  return serialize(() =>
    withDb(async db => {
      const row = await db.getFirstAsync<{ cached_at: number; catalog_json: string }>(
        "SELECT cached_at, catalog_json FROM map_catalog WHERE id = 1",
      );
      if (!row) return null;
      return {
        catalog: JSON.parse(row.catalog_json) as MapCatalog,
        cachedAt: row.cached_at,
      };
    }, null),
  );
}

export function formatCacheAge(cachedAt: number, now = Date.now()): string {
  const elapsed = Math.max(0, now - cachedAt);
  const mins = Math.floor(elapsed / 60_000);
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins} min ago`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours} hr ago`;
  const days = Math.floor(hours / 24);
  return `${days} ${days === 1 ? "day" : "days"} ago`;
}
