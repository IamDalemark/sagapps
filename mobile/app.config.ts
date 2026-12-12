import type { ExpoConfig } from "expo/config";

const config: ExpoConfig = {
  name: "Sagapps",
  slug: "sagapps",
  scheme: "sagapps",
  platforms: ["android"],
  android: {
    package: "ph.sagapps.pilot",
    blockedPermissions: [
      "android.permission.RECORD_AUDIO",
      "android.permission.ACCESS_BACKGROUND_LOCATION",
    ],
  },
  plugins: [
    "expo-router",
    "@rnmapbox/maps",
    ["expo-build-properties", { android: { minSdkVersion: 31 } }],
  ],
};

export default config;
