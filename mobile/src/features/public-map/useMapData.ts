import { useEffect, useRef, useState } from "react";
import { mapCatalog, mapCells, type MapCatalog, type MapFilters, type MapSnapshot } from "../../api";
import {
  filterCacheKey,
  readCachedCatalog,
  readCachedSnapshot,
  readLatestCachedSnapshot,
  saveCatalog,
  saveSnapshot,
} from "./cache";

type Result<T> = {
  key: string;
  data?: T;
  actualFilters?: MapFilters;
  cachedAt?: number;
  offline?: boolean;
  failed?: boolean;
};

function useRequest<T>(
  key: string | null,
  load: (key: string, signal: AbortSignal) => Promise<T>,
  onSuccess: (key: string, data: T) => void,
  onFailure: (key: string) => Promise<Omit<Result<T>, "key"> | null>,
) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<Result<T>>();
  const seqRef = useRef(0);
  const activeKeyRef = useRef<string | null>(key);
  activeKeyRef.current = key;

  useEffect(() => {
    if (!key) return;
    const seq = ++seqRef.current;
    const controller = new AbortController();
    const isStale = () => controller.signal.aborted || seqRef.current !== seq || activeKeyRef.current !== key;
    const timer = setTimeout(() => {
      controller.abort();
    }, 15000);

    async function run() {
      try {
        const data = await load(key!, controller.signal);
        if (isStale()) return;
        onSuccess(key!, data);
        setResult({ key: key!, data, cachedAt: Date.now(), offline: false, failed: false });
      } catch {
        if (seqRef.current !== seq || activeKeyRef.current !== key) return;
        const fallback = await onFailure(key!).catch(() => null);
        if (seqRef.current !== seq || activeKeyRef.current !== key) return;
        setResult(previous => {
          if (fallback?.data) {
            return { key: key!, ...fallback, offline: true, failed: true };
          }
          if (previous?.key === key && previous.data) {
            return { ...previous, offline: true, failed: true };
          }
          return { key: key!, failed: true, offline: true };
        });
      } finally {
        clearTimeout(timer);
      }
    }

    void run();
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [key, load, onSuccess, onFailure, attempt]);

  return {
    ...(result?.key === key ? result : undefined),
    retry: () => {
      setResult(previous => (previous?.key === key && previous.data
        ? { ...previous, failed: false }
        : undefined));
      setAttempt(value => value + 1);
    },
  };
}

const loadCatalog = (_key: string, signal: AbortSignal) => mapCatalog(signal);
const persistCatalog = (_key: string, data: MapCatalog) => {
  void saveCatalog(data);
};
const fallbackCatalog = async () => {
  const cached = await readCachedCatalog();
  return cached ? { data: cached.catalog, cachedAt: cached.cachedAt } : null;
};

const loadSnapshot = (key: string, signal: AbortSignal) => mapCells(JSON.parse(key), signal);
const persistSnapshot = (key: string, data: MapSnapshot) => {
  void saveSnapshot(JSON.parse(key) as MapFilters, data);
};
const fallbackSnapshot = async (key: string) => {
  const filters = JSON.parse(key) as MapFilters;
  const cached = (await readCachedSnapshot(filters)) ?? (await readLatestCachedSnapshot(filters.area));
  return cached
    ? { data: cached.snapshot, actualFilters: cached.filters, cachedAt: cached.cachedAt }
    : null;
};

export function useMapCatalog() {
  return useRequest<MapCatalog>("catalog", loadCatalog, persistCatalog, fallbackCatalog);
}

export function useMapSnapshot(filters: MapFilters | null) {
  const key = filters ? filterCacheKey(filters) : null;
  return useRequest<MapSnapshot>(key, loadSnapshot, persistSnapshot, fallbackSnapshot);
}
