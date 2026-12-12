import { ScrollView, StyleSheet, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";

export default function Guest() {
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
          <Text style={styles.badge}>Guest</Text>
        </View>
        <Text accessibilityRole="header" style={styles.title}>Coverage map</Text>
        <View style={styles.map}>
          <View style={styles.notice}>
            <Text style={styles.heading}>Map unavailable</Text>
            <Text style={styles.body}>This build needs map and service settings.</Text>
          </View>
        </View>
        <View style={styles.privacy}>
          <Text style={styles.heading}>Location sharing is off</Text>
          <Text style={styles.body}>
            Browse without sharing your location. Mapbox receives requests for the areas you view.
          </Text>
        </View>
      </ScrollView>
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#FAFAF5" },
  content: { flexGrow: 1, padding: 20, gap: 18, maxWidth: 900, width: "100%", alignSelf: "center" },
  bar: { flexDirection: "row", justifyContent: "space-between", alignItems: "center", flexWrap: "wrap", gap: 8 },
  brand: { flexDirection: "row", alignItems: "center", gap: 10 },
  signal: { flexDirection: "row", alignItems: "flex-end", backgroundColor: "#005E54", padding: 9, gap: 3, borderRadius: 12 },
  line: { backgroundColor: "#B9F5CD", width: 5, borderRadius: 3 },
  name: { fontWeight: "800", fontSize: 23, color: "#123632" },
  badge: { backgroundColor: "#DEF1E8", color: "#005646", paddingHorizontal: 14, paddingVertical: 7, borderRadius: 18, fontWeight: "600" },
  title: { color: "#123632", fontSize: 32, fontWeight: "700", letterSpacing: -0.8 },
  map: { minHeight: 300, flexGrow: 1, backgroundColor: "#E6EDEA", borderRadius: 22, overflow: "hidden", justifyContent: "center" },
  notice: { padding: 28, gap: 6 },
  heading: { color: "#123632", fontWeight: "700", fontSize: 18 },
  body: { color: "#425C57", fontSize: 16, lineHeight: 23 },
  privacy: { gap: 6, paddingHorizontal: 4 },
});
