import { RadioCheck } from "../components/RadioCheck";
import { Link } from "expo-router";
import { useSession } from "../features/identity/Session";
import Mapbox from "@rnmapbox/maps";
import { useEffect, useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";

import { checkService, publicConfig } from "../api";

function Basemap() {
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
      <Mapbox.MapView
        testID="basemap"
        style={StyleSheet.absoluteFill}
        onMapLoadingError={() => setState("failed")}
      >
        <Mapbox.Camera defaultSettings={{ centerCoordinate: [122.55, 10.72], zoomLevel: 13 }} />
      </Mapbox.MapView>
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
          <Text style={styles.body}>We couldn’t connect to the map or coverage service.</Text>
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
        <View style={styles.map}>
          <Basemap />
        </View>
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
