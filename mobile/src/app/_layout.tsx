import { SessionProvider, useSession } from "../features/identity/Session";
import { startReadingSync } from "../features/measurements/sync";
import { Stack } from "expo-router";
import { StatusBar } from "expo-status-bar";
import { useEffect, useRef } from "react";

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
  return (
    <SessionProvider>
      <ReadingSync />
      <StatusBar style="dark" />
      <Stack screenOptions={{ headerShown: false }} />
    </SessionProvider>
  );
}
