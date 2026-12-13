import { useEffect, useState } from "react";
import { mapCatalog, mapCells, type MapCatalog, type MapFilters, type MapSnapshot } from "../../api";

type Result<T> = { key: string; data?: T; failed?: boolean };

function useRequest<T>(key: string | null, load: (key: string, signal: AbortSignal) => Promise<T>) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<Result<T>>();
  useEffect(() => {
    if (!key) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      controller.abort();
      setResult({ key, failed: true });
    }, 15000);
    void load(key, controller.signal).then(
      data => { if (!controller.signal.aborted) setResult({ key, data }); },
      () => { if (!controller.signal.aborted) setResult({ key, failed: true }); },
    ).finally(() => clearTimeout(timer));
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [key, load, attempt]);

  return {
    ...(result?.key === key ? result : undefined),
    retry: () => {
      setResult(undefined);
      setAttempt(value => value + 1);
    },
  };
}

const loadCatalog = (_key: string, signal: AbortSignal) => mapCatalog(signal);
const loadSnapshot = (key: string, signal: AbortSignal) => mapCells(JSON.parse(key), signal);

export function useMapCatalog() {
  return useRequest<MapCatalog>("catalog", loadCatalog);
}

export function useMapSnapshot(filters: MapFilters | null) {
  return useRequest<MapSnapshot>(filters ? JSON.stringify(filters) : null, loadSnapshot);
}
