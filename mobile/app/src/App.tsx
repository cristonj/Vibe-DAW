// Welcome, list rows and header menu adapted from T3 Code mobile. See THIRD_PARTY.md.
import React, { useEffect, useState, useCallback } from "react";
import {
  ActivityIndicator,
  Linking,
  Pressable,
  RefreshControl,
  ScrollView,
  StatusBar,
  useWindowDimensions,
  TextInput,
  View,
} from "react-native";
import {
  NavigationContainer,
  DarkTheme,
  useFocusEffect,
} from "@react-navigation/native";
import { createNativeStackNavigator } from "@react-navigation/native-stack";
import { SafeAreaProvider, SafeAreaView } from "react-native-safe-area-context";
import { CameraView, useCameraPermissions } from "expo-camera";
import { useFonts } from "expo-font";
import { status, pair, unlink, call, demo, setDemo } from "./connect";
import {
  Button,
  EmptyState,
  IconButton,
  Menu,
  Notice,
  Row,
  Txt,
  explain,
  s,
  type Routes,
  type Screen,
} from "./ui";
import { c, font, type } from "./theme";
import {
  IconChevronRight,
  icons,
  IconExternalLink,
  IconLogout,
  IconMusic,
  IconQrcode,
  IconUnlink,
} from "./icons";
import { ago, type Item } from "./state";
import { Wordmark, Launch } from "./Brand";
import * as SplashScreen from "expo-splash-screen";
import { NewSong } from "./NewSong";
import Song from "./Song";
import Thread from "./Thread";
import ScoreScreen from "./score/ScoreScreen";
import type { ScoreResult } from "./score/types";
void SplashScreen.preventAutoHideAsync().catch(() => {});
const PRIVACY =
  "https://github.com/cristonj/Vibe-DAW/blob/main/docs/guide.md#privacy-and-provider-terms";
const Stack = createNativeStackNavigator<Routes>();
function Pair({ done }: { done: () => void }) {
  const [code, set] = useState(""),
    [scan, show] = useState(false),
    [permission, request] = useCameraPermissions(),
    [error, fail] = useState(""),
    [busy, wait] = useState(false);
  const lock = React.useRef(false);
  async function submit(value: string) {
    if (lock.current || !value.startsWith("vibe1-")) return;
    lock.current = true;
    wait(true);
    show(false);
    fail("");
    try {
      await pair(value);
      done();
    } catch (e) {
      fail(explain(e));
    } finally {
      lock.current = false;
      wait(false);
    }
  }
  return (
    <SafeAreaView style={[s.fill, { backgroundColor: c.screen }]}>
      <ScrollView
        contentContainerStyle={{
          flexGrow: 1,
          justifyContent: "center",
          padding: 24,
          gap: 12,
        }}
        automaticallyAdjustKeyboardInsets
        keyboardShouldPersistTaps="handled"
      >
        <View style={{ alignItems: "center", paddingBottom: 20 }}>
          {!scan && (
            <View style={{ marginBottom: 24 }}>
              <Wordmark width={156} />
            </View>
          )}
          <Txt accessibilityRole="header" role="display" weight="bold">
            Pair with Vibe
          </Txt>
          <Txt
            color={c.muted}
            style={{ textAlign: "center", marginTop: 12, maxWidth: 310 }}
          >
            On your computer, open Projects, then Connect. Turn on Host on this
            computer and choose Pair a device.
          </Txt>
        </View>
        {scan && (
          <CameraView
            style={{ height: 300, borderRadius: 24, overflow: "hidden" }}
            barcodeScannerSettings={{ barcodeTypes: ["qr"] }}
            onBarcodeScanned={({ data }) => submit(data)}
          />
        )}
        <Button
          full
          light={!scan}
          icon={IconQrcode}
          label={scan ? "Close scanner" : "Scan QR code"}
          on={async () => {
            if (scan) return show(false);
            fail("");
            if (permission?.granted || (await request()).granted) show(true);
            else fail("Allow camera access in Settings or paste a code.");
          }}
        />
        <TextInput
          accessibilityLabel="Pairing code"
          autoCapitalize="none"
          autoCorrect={false}
          keyboardAppearance="dark"
          selectionColor={c.foreground}
          style={{
            minHeight: 52,
            borderRadius: 16,
            borderWidth: 1,
            borderColor: c.border,
            backgroundColor: c.card,
            paddingHorizontal: 16,
            fontFamily: font.regular,
            fontSize: type.body.fontSize,
            color: c.foreground,
          }}
          placeholder="Or paste the pairing code"
          placeholderTextColor={c.muted}
          value={code}
          onChangeText={set}
          onSubmitEditing={() => submit(code.trim())}
        />
        <Button
          full
          label="Pair"
          loading={busy}
          disabled={!code.trim().startsWith("vibe1-")}
          on={() => submit(code.trim())}
        />
        {!!error && <Notice message={error} />}
        <Pressable
          accessibilityRole="button"
          onPress={() => {
            setDemo(true);
            done();
          }}
          style={({ pressed }) => ({
            minHeight: 48,
            alignItems: "center",
            justifyContent: "center",
            opacity: pressed ? 0.7 : 1,
          })}
        >
          <Txt
            role="footnote"
            color={c.muted}
            style={{ textDecorationLine: "underline" }}
          >
            Try the demo
          </Txt>
        </Pressable>
      </ScrollView>
    </SafeAreaView>
  );
}
function Songs({ navigation, reset }: Screen<"Songs"> & { reset: () => void }) {
  const [items, set] = useState<Item[]>([]),
    [busy, wait] = useState(false),
    [error, fail] = useState("");
  const load = useCallback(async () => {
    wait(true);
    fail("");
    try {
      set((await call<{ items: Item[] }>({ type: "list" })).items);
    } catch (e) {
      fail(explain(e));
    } finally {
      wait(false);
    }
  }, []);
  useFocusEffect(
    useCallback(() => {
      void load();
    }, [load]),
  );
  React.useLayoutEffect(
    () =>
      navigation.setOptions({
        headerRight: () => (
          <Menu
            actions={[
              {
                id: "privacy",
                title: "Privacy",
                icon: IconExternalLink,
                on: () => {
                  Linking.openURL(PRIVACY).catch((e) => fail(explain(e)));
                },
              },
              {
                id: "icons",
                title: "Icon credits",
                icon: IconExternalLink,
                on: () => {
                  Linking.openURL(
                    "https://github.com/cristonj/shared-icons",
                  ).catch((e) => fail(explain(e)));
                },
              },
              {
                id: "leave",
                title: demo ? "Exit demo" : "Unlink this phone",
                icon: demo ? IconLogout : IconUnlink,
                danger: true,
                on: async () => {
                  try {
                    await unlink();
                    reset();
                  } catch (e) {
                    fail(explain(e));
                  }
                },
              },
            ]}
          >
            {(open) => (
              <IconButton
                icon={icons.Ellipsis}
                label="Song menu"
                size={36}
                on={open}
              />
            )}
          </Menu>
        ),
      }),
    [navigation, reset],
  );
  return (
    <ScrollView
      contentContainerStyle={{ flexGrow: 1, paddingBottom: 56 }}
      refreshControl={
        <RefreshControl
          refreshing={busy}
          onRefresh={load}
          tintColor={c.muted}
        />
      }
    >
      <NewSong navigation={navigation} />
      {demo && (
        <Txt
          role="footnote"
          color={c.muted}
          style={{ paddingHorizontal: 20, paddingBottom: 6 }}
        >
          Demo library
        </Txt>
      )}
      {error ? (
        <EmptyState title="Open Vibe on that computer" detail={error}>
          <Button light label="Retry" on={load} />
        </EmptyState>
      ) : !busy && !items.length ? (
        <EmptyState
          title="No shared songs yet"
          detail="Save a song to this computer's library in Vibe and it appears here."
        />
      ) : null}
      {items.map((item, i) => (
        <Row
          key={item.id}
          inset={74}
          last={i === items.length - 1}
          on={() => navigation.navigate("Song", item)}
        >
          <View style={[s.row, { gap: 14 }]}>
            <View
              style={{
                width: 40,
                height: 40,
                borderRadius: 12,
                alignItems: "center",
                justifyContent: "center",
                backgroundColor: c.subtle,
              }}
            >
              <IconMusic size={20} color={c.foreground} />
            </View>
            <View style={s.fill}>
              <Txt weight="medium" numberOfLines={1}>
                {item.name}
              </Txt>
              <Txt role="label" color={c.muted} style={{ marginTop: 2 }}>
                {item.bpm} BPM
              </Txt>
            </View>
            <Txt role="label" color={c.muted}>
              {ago(item.updatedAt)}
            </Txt>
            <IconChevronRight size={16} color={c.muted} />
          </View>
        </Row>
      ))}
    </ScrollView>
  );
}
export default function App() {
  const [paired, set] = useState<boolean>(),
    [error, fail] = useState("");
  // A font that fails to load falls back to the system font.
  const [loaded, fontError] = useFonts({
    [font.regular]: require("@expo-google-fonts/dm-sans/400Regular/DMSans_400Regular.ttf"),
    [font.medium]: require("@expo-google-fonts/dm-sans/500Medium/DMSans_500Medium.ttf"),
    [font.bold]: require("@expo-google-fonts/dm-sans/700Bold/DMSans_700Bold.ttf"),
  });
  function check() {
    fail("");
    status()
      .then((x) => set(x.paired))
      .catch((e) => fail(explain(e)));
  }
  useEffect(check, []);
  const { width } = useWindowDimensions();
  const ready = (loaded || !!fontError) && (paired !== undefined || !!error);
  useEffect(() => {
    if (ready) void SplashScreen.hideAsync().catch(() => {});
  }, [ready]);
  return (
    <SafeAreaProvider style={{ backgroundColor: c.screen }}>
      <StatusBar barStyle="light-content" />
      {!ready ? (
        <Launch />
      ) : paired === undefined ? (
        error ? (
          <SafeAreaView style={[s.fill, { justifyContent: "center" }]}>
            <EmptyState title="Couldn't check pairing" detail={error}>
              <Button light label="Retry" on={check} />
            </EmptyState>
          </SafeAreaView>
        ) : (
          <ActivityIndicator color={c.muted} style={s.fill} />
        )
      ) : !paired ? (
        <Pair done={() => set(true)} />
      ) : (
        <NavigationContainer
          theme={{
            ...DarkTheme,
            colors: {
              ...DarkTheme.colors,
              background: c.screen,
              card: c.screen,
              border: c.border,
              primary: c.foreground,
              text: c.foreground,
            },
          }}
        >
          <Stack.Navigator
            screenOptions={{
              headerShadowVisible: false,
              headerStyle: { backgroundColor: c.screen },
              headerTintColor: c.foreground,
              headerTitleStyle: { fontFamily: font.bold, fontSize: 18 },
              headerBackButtonDisplayMode: "minimal",
            }}
          >
            <Stack.Screen
              name="Songs"
              options={{ headerTitle: () => <Wordmark width={94} /> }}
            >
              {(props) => <Songs {...props} reset={() => set(false)} />}
            </Stack.Screen>
            <Stack.Screen
              name="Song"
              component={Song}
              options={({ route }) => ({
                title: route.params.name,
                headerRight: () => (
                  <View style={{ paddingRight: 16 }}>
                    <Wordmark width={width < 360 ? 72 : 82} />
                  </View>
                ),
              })}
            />
            <Stack.Screen
              name="Score"
              options={({ route }) => ({
                title: route.params.name,
                headerRight: () => (
                  <View style={{ paddingRight: 16 }}>
                    <Wordmark width={width < 360 ? 72 : 82} />
                  </View>
                ),
              })}
            >
              {({ route }) => (
                <ScoreScreen
                  songId={route.params.id}
                  call={(r) => call<ScoreResult>(r)}
                />
              )}
            </Stack.Screen>
            <Stack.Screen
              name="Thread"
              component={Thread}
              options={({ route }) => ({
                title: route.params.title,
                headerRight: () => (
                  <View style={{ paddingRight: 16 }}>
                    <Wordmark width={width < 360 ? 66 : 76} />
                  </View>
                ),
                headerTitle: () => (
                  <View style={{ maxWidth: Math.min(240, width - 190) }}>
                    <Txt weight="bold" numberOfLines={1}>
                      {route.params.title}
                    </Txt>
                    {!!route.params.song && (
                      <Txt role="caption" color={c.muted} numberOfLines={1}>
                        {route.params.song}
                      </Txt>
                    )}
                  </View>
                ),
              })}
            />
          </Stack.Navigator>
        </NavigationContainer>
      )}
    </SafeAreaProvider>
  );
}
