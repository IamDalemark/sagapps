import type { ExpoConfig } from "expo/config";

// Expo inlines public variables, so reject credentials before Metro builds.
const token = process.env.EXPO_PUBLIC_MAPBOX_TOKEN;
const origin = process.env.EXPO_PUBLIC_API_URL;
if ((token && !/^pk\.[\w-]+\.[\w-]+$/.test(token)) ||
    (origin && !/^https:\/\/[\w.-]+(?::\d{1,5})?\/?$/.test(origin))) {
  throw new Error("Expected a public Mapbox token and an HTTPS origin without credentials.");
}

const config: ExpoConfig = {
  name: "Sagapps",
  slug: "sagapps",
  scheme: "sagapps",
  platforms: ["android"],
  android: {
    package: "ph.sagapps.pilot",
    permissions: ["android.permission.POST_NOTIFICATIONS"],
    blockedPermissions: [
      "android.permission.RECORD_AUDIO",
      "android.permission.ACCESS_BACKGROUND_LOCATION",
    ],
  },
  plugins: [
    "expo-router",
    "@rnmapbox/maps",
    ["expo-location", { isAndroidForegroundServiceEnabled: true }],
    ["expo-sqlite", { useSQLCipher: true }],
    ["expo-build-properties", { android: { minSdkVersion: 31 } }],
  ],
};

export default config;
