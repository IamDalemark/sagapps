import { Link } from "expo-router";
import { Pressable, ScrollView, Text } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { useMeasurementAccess } from "../features/measurements/access";
import { Balance } from "../features/rewards/Balance";

export default function Earnings() {
  const { signedIn, access, accessToken, failed, reload } = useMeasurementAccess(false);
  return <SafeAreaView style={{ flex: 1, backgroundColor: "#FAFAF5" }}>
    <ScrollView contentContainerStyle={{ maxWidth: 560, width: "100%", alignSelf: "center", padding: 22, gap: 16 }}>
      <Link href="/history" style={{ color: "#005646", fontWeight: "700", paddingVertical: 14 }}>‹ History</Link>
      <Text accessibilityRole="header" style={{ color: "#123632", fontSize: 30, fontWeight: "700" }}>Earnings</Text>
      {!signedIn ? <Link href="/account">Sign in to view earnings</Link> :
        access ? <Balance key={JSON.stringify(access.scope)} origin={access.scope.origin} bearer={accessToken} /> :
          failed ? <Pressable accessibilityRole="button" onPress={reload}><Text>Retry account</Text></Pressable> :
            <Text>Opening account…</Text>}
    </ScrollView>
  </SafeAreaView>;
}
