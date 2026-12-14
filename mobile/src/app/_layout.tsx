import { SessionProvider, useSession } from "../features/identity/Session";
import { reconcileBackgroundCollection } from "../features/measurements/background";
import { BackgroundStop } from "../features/measurements/BackgroundCollection";
import { startReadingSync } from "../features/measurements/sync";
import { Stack } from "expo-router";
import { StatusBar } from "expo-status-bar";
import { useEffect, useRef } from "react";
import { AppState } from "react-native";

function ReadingSync() {
  const { signedIn, accessToken } = useSession();
  const token = useRef(accessToken);
  useEffect(() => { token.current = accessToken; }, [accessToken]);
  useEffect(() => {
    if (signedIn) return startReadingSync(() => token.current());
  }, [signedIn]);
  return null;
}

export default function Layout() {
  useEffect(() => {
    const reconcile = () => { void reconcileBackgroundCollection().catch(() => undefined); };
    reconcile();
    const appState = AppState.addEventListener("change", state => {
      if (state === "active") reconcile();
    });
    return () => appState.remove();
  }, []);
  return (
    <SessionProvider>
      <ReadingSync />
      <StatusBar style="dark" />
      <Stack screenOptions={{ headerShown: false }}>
        <Stack.Screen name="earnings" options={{ title: "Test SGP earnings" }} />
      </Stack>
      <BackgroundStop />
    </SessionProvider>
  );
}
