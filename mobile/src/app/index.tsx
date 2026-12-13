import { RadioCheck } from "../components/RadioCheck";
import { Link } from "expo-router";
import { useSession } from "../features/identity/Session";
import Mapbox from "@rnmapbox/maps";
import { useEffect, useState, useRef, useMemo } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";

import * as Location from "expo-location";
import { checkService, publicConfig, type MapArea, type MapFilters } from "../api";
import { Overlay, cellPolygons } from "../features/public-map/Overlay";
import { AreaList } from "../features/public-map/AreaList";
import { Detail } from "../features/public-map/Detail";
import { Filters } from "../features/public-map/Filters";
import { Legend } from "../features/public-map/Legend";
import { useMapCatalog, useMapSnapshot } from "../features/public-map/useMapData";

type BasemapProps = {
  area?: MapArea;
  shape: ReturnType<typeof cellPolygons>;
  onSelect: (cell: string) => void;
};

function Basemap({ area, shape, onSelect }: BasemapProps) {
  const camera = useRef<Mapbox.Camera>(null);
  const [locating, setLocating] = useState(false);
  const [locationMessage, setLocationMessage] = useState("");
  async function locate() {
    setLocating(true);
    setLocationMessage("");
    try {
      const permission = await Location.requestForegroundPermissionsAsync();
      if (!permission.granted) {
        setLocationMessage("Location access was declined. You can keep browsing the map.");
        return;
      }
      const { coords } = await Location.getCurrentPositionAsync({ accuracy: Location.Accuracy.Balanced });
      camera.current?.setCamera({ centerCoordinate: [coords.longitude, coords.latitude], zoomLevel: 14 });
    } catch {
      setLocationMessage("Your location could not be found.");
    } finally {
      setLocating(false);
    }
  }
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<"missing" | "loading" | "ready" | "failed">("loading");
  useEffect(() => {
    const config = publicConfig(process.env.EXPO_PUBLIC_API_URL, process.env.EXPO_PUBLIC_MAPBOX_TOKEN);
    if (!config) {
      setState("missing");
      return;
    }
    const controller = new AbortController();
    const { signal } = controller;
    const timer = setTimeout(() => {
      controller.abort();
      setState("failed");
    }, 10000);

    async function connect({ origin, publicToken }: NonNullable<typeof config>) {
      try {
        const online = await checkService(origin, signal);
        if (signal.aborted) return;
        if (!online) {
          setState("failed");
          return;
        }
        await Mapbox.setAccessToken(publicToken);
        if (signal.aborted) return;
        Mapbox.setTelemetryEnabled(false);
        setState("ready");
      } catch {
        if (!signal.aborted) setState("failed");
      } finally {
        clearTimeout(timer);
      }
    }

    setState("loading");
    void connect(config);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [attempt]);

  if (state === "ready") {
    return (
      <>
        <View style={styles.map}>
          <Mapbox.MapView
            testID="basemap"
            style={StyleSheet.absoluteFill}
            onMapLoadingError={() => setState("failed")}
          >
            <Mapbox.Camera key={area?.area} ref={camera} defaultSettings={{
              centerCoordinate: area ? [area.center[1], area.center[0]] : [122.55, 10.72],
              zoomLevel: 13,
            }} />
            {shape.features.length > 0 && <Overlay shape={shape} onSelect={onSelect} />}
          </Mapbox.MapView>
        </View>
        <Pressable accessibilityRole="button" disabled={locating} onPress={() => void locate()}>
          <Text style={styles.retry}>{locating ? "Locating…" : "Locate me"}</Text>
        </Pressable>
        {locationMessage ? <Text accessibilityLiveRegion="polite">{locationMessage}</Text> : null}
      </>
    );
  }

  return (
    <View style={styles.notice} accessibilityLiveRegion="polite">
      <Text style={styles.heading}>{state === "loading" ? "Connecting…" : "Map unavailable"}</Text>
      {state === "missing" && (
        <Text style={styles.body}>This build needs map and service settings.</Text>
      )}
      {state === "failed" && (
        <>
          <Text style={styles.body}>We couldn’t load the basemap.</Text>
          <Pressable accessibilityRole="button" onPress={() => setAttempt(value => value + 1)}>
            <Text style={styles.retry}>Try again</Text>
          </Pressable>
        </>
      )}
    </View>
  );
}

export default function Guest() {
  const { signedIn } = useSession();
  const catalog = useMapCatalog();
  const [choices, setChoices] = useState<Partial<MapFilters>>({});
  const [selected, setSelected] = useState<string>();
  const [comparison, compare] = useState("");
  const area = catalog.data?.areas.find(item => item.area === choices.area) ?? catalog.data?.areas[0];
  const week = choices.week ?? catalog.data?.latest_week;
  const carriers = catalog.data?.carriers ?? [];
  const carrier = choices.carrier ?? (carriers.includes("Globe") ? "Globe" : carriers[0]);
  const metric = choices.metric ?? "service";
  const filters: MapFilters | null = area && week && carrier
    ? { area: area.area, week, carrier, metric, band: choices.band, context: choices.context }
    : null;
  const snapshot = useMapSnapshot(filters);
  const shape = useMemo(() => cellPolygons(
    snapshot.data ? area?.cells ?? [] : [], snapshot.data?.cells ?? [], metric,
  ), [snapshot.data, area, metric]);
  const selectedIndex = selected != null && area ? area.cells.indexOf(selected) : -1;
  return (
    <SafeAreaView style={styles.screen}>
      <ScrollView contentContainerStyle={styles.content}>
        <View style={styles.bar}>
          <View style={styles.brand}>
            <View style={styles.signal} accessible={false}>
              {[8, 14, 20].map(height => (
                <View key={height} style={[styles.line, { height }]} />
              ))}
            </View>
            <Text style={styles.name}>Sagapps</Text>
          </View>
          <View style={styles.brand}>
            {!signedIn && <Text style={styles.badge}>Guest</Text>}
            <Link href="/account" style={styles.account}>Account</Link>
          </View>
        </View>
        <Text accessibilityRole="header" style={styles.title}>Coverage map</Text>
        <Basemap area={area} shape={shape} onSelect={setSelected} />
        {week && carrier && <Legend week={week} carrier={carrier} metric={metric} />}
        {snapshot.data && <Text>Published {snapshot.data.release.generated_at.slice(0, 10)} UTC</Text>}
        {filters && !snapshot.data && !snapshot.failed &&
          <Text accessibilityLiveRegion="polite">Loading weekly coverage…</Text>}
        {catalog.data && filters && <Filters catalog={catalog.data} filters={filters}
          change={patch => setChoices(previous => ({ ...previous, ...patch }))}
          reset={() => { setChoices(previous => ({ area: previous.area })); compare(""); }} />}
        {catalog.data && <AreaList areas={catalog.data.areas} active={area?.area}
          rows={snapshot.data?.cells} metric={metric} selected={selected} onCell={setSelected}
          onArea={next => {
            if (next !== area?.area) {
              setChoices(previous => ({ ...previous, area: next }));
              setSelected(undefined);
              compare("");
            }
          }} />}
        {area && selected && selectedIndex >= 0 && filters && snapshot.data &&
          <Detail label={`${area.label} · Cell ${selectedIndex + 1}`} cell={selected}
            filters={filters} snapshot={snapshot.data} carriers={carriers} comparison={comparison} compare={compare}
            close={() => { setSelected(undefined); compare(""); }} />}
        {(catalog.failed || snapshot.failed) && (
          <Pressable accessibilityRole="button" onPress={catalog.failed ? catalog.retry : snapshot.retry}>
            <Text style={styles.retry}>Coverage unavailable. Try again</Text>
          </Pressable>
        )}
        {catalog.data && !week && <Text>No weekly coverage release is available yet.</Text>}
        <View style={styles.privacy}>
          <Text style={styles.heading}>Location sharing is off</Text>
          <Text style={styles.body}>
            Browse without sharing your location. Mapbox receives requests for the areas you view.
          </Text>
          {__DEV__ && <RadioCheck />}
        </View>
      </ScrollView>
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  retry: { paddingVertical: 16, fontWeight: "700", color: "#005646", fontSize: 17 },
  screen: { flex: 1, backgroundColor: "#FAFAF5" },
  content: { flexGrow: 1, padding: 20, gap: 18, maxWidth: 900, width: "100%", alignSelf: "center" },
  bar: { flexDirection: "row", justifyContent: "space-between", alignItems: "center", flexWrap: "wrap", gap: 8 },
  brand: { flexDirection: "row", alignItems: "center", gap: 10 },
  signal: { flexDirection: "row", alignItems: "flex-end", backgroundColor: "#005E54", padding: 9, gap: 3, borderRadius: 12 },
  line: { backgroundColor: "#B9F5CD", width: 5, borderRadius: 3 },
  name: { fontWeight: "800", fontSize: 23, color: "#123632" },
  account: { color: "#005646", fontWeight: "700", paddingVertical: 14, fontSize: 16 },
  badge: { backgroundColor: "#DEF1E8", color: "#005646", paddingHorizontal: 14, paddingVertical: 7, borderRadius: 18, fontWeight: "600" },
  title: { color: "#123632", fontSize: 32, fontWeight: "700", letterSpacing: -0.8 },
  map: { minHeight: 300, flexGrow: 1, backgroundColor: "#E6EDEA", borderRadius: 22, overflow: "hidden", justifyContent: "center" },
  notice: { padding: 28, gap: 6 },
  heading: { color: "#123632", fontWeight: "700", fontSize: 18 },
  body: { color: "#425C57", fontSize: 16, lineHeight: 23 },
  privacy: { gap: 6, paddingHorizontal: 4 },
});
