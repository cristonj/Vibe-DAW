export default {
  name: "Vibe",
  slug: "vibe-daw",
  owner: "crisj",
  version: "2.0.0",
  scheme: "vibe",
  icon: "./assets/icon.png",
  userInterfaceStyle: "dark",
  plugins: [
    [
      "expo-splash-screen",
      {
        image: "./assets/wordmark.png",
        imageWidth: 186,
        resizeMode: "contain",
        backgroundColor: "#10121D",
      },
    ],
    [
      "expo-audio",
      {
        microphonePermission:
          "Record vocal takes, attach audio to chat or dictate a message through your paired computer.",
        recordAudioAndroid: false,
        enableBackgroundPlayback: false,
      },
    ],
  ],
  ios: {
    bundleIdentifier: "org.vibedaw.app",
    appleTeamId: "FRW37USW79",
    supportsTablet: true,
    infoPlist: {
      ITSAppUsesNonExemptEncryption: false,
      NSCameraUsageDescription:
        "Scan the pairing code shown by Vibe on your computer.",
      NSLocalNetworkUsageDescription:
        "Connect directly to Vibe on computers on your network.",
    },
  },
  extra: { eas: { projectId: "2bed4eb6-60cb-45e2-a29f-466d8f72564f" } },
};
