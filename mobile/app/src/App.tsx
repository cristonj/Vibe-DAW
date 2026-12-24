// Welcome, list rows and header menu adapted from T3 Code mobile. See THIRD_PARTY.md.
import { Usage } from "./Usage";
import React, { useEffect, useState, useCallback } from "react";
import {
  ActivityIndicator,
  Linking,
  Pressable,
  RefreshControl,
  FlatList,
  ScrollView,
  StatusBar,
  useWindowDimensions,
  TextInput,
  View,
} from "react-native";
import { PlaybackProvider, MiniPlayer } from "./Playback";
import {
  NavigationContainer,
  DarkTheme,
  useFocusEffect,
  useNavigationContainerRef,
} from "@react-navigation/native";
import { createNativeStackNavigator } from "@react-navigation/native-stack";
import { SafeAreaProvider, SafeAreaView } from "react-native-safe-area-context";
import { CameraView, useCameraPermissions } from "expo-camera";
import { useFonts } from "expo-font";
import {
  advertised,
  supports,
  status,
  pair,
  unlink,
  call,
  demo,
  setDemo,
} from "./connect";
import {
  Button,
  EmptyState,
  IconButton,
  Menu,
  Notice,
  Row,
  Search,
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
import { library, ago, type Item } from "./state";
import { Wordmark, Launch, headerMark } from "./Brand";
import * as SplashScreen from "expo-splash-screen";
import { NewSong } from "./NewSong";
import { SongMenu } from "./SongMenu";
import Song from "./Song";
import Thread from "./Thread";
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
  const [settings, openSettings] = useState(false);
  const [query, search] = useState(""),
    [byName, sort] = useState(false);
  const [items, set] = useState<Item[]>([]),
    [busy, wait] = useState(false),
    [error, fail] = useState("");
  const results = React.useMemo(
    () => library(items, query, byName),
    [items, query, byName],
  );
  const duplicates = React.useMemo(() => {
    const seen = new Set<string>(),
      repeated = new Set<string>();
    for (const item of items) {
      if (seen.has(item.name)) repeated.add(item.name);
      seen.add(item.name);
    }
    return repeated;
  }, [items]);
  const generation = React.useRef(0);
  const load = useCallback(async () => {
    const token = ++generation.current;
    wait(true);
    fail("");
    try {
      const result = await call<{ items: Item[]; capabilities?: string[] }>({
        type: "list",
      });
      if (token === generation.current) {
        advertised(result.capabilities);
        set(result.items);
      }
    } catch (e) {
      if (token === generation.current) fail(explain(e));
    } finally {
      if (token === generation.current) wait(false);
    }
  }, []);
  useFocusEffect(
    useCallback(() => {
      void load();
      return () => {
        generation.current++;
      };
    }, [load]),
  );
  const usage = supports("usage"),
    manage = supports("songs");
  const names = React.useMemo(() => items.map((item) => item.name), [items]);
  React.useLayoutEffect(
    () =>
      navigation.setOptions({
        headerRight: () => (
          <Menu
            actions={[
              ...(usage
                ? [
                    {
                      id: "usage",
                      title: "Settings",
                      detail: "Producer usage",
                      icon: icons.Settings,
                      on: () => openSettings(true),
                    },
                  ]
                : []),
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
    [navigation, reset, usage],
  );
  return (
    <>
      {settings && <Usage close={() => openSettings(false)} />}
      <FlatList
        data={results}
        keyExtractor={(item) => item.id}
        automaticallyAdjustKeyboardInsets
        keyboardShouldPersistTaps="handled"
        keyboardDismissMode="on-drag"
        contentContainerStyle={{ flexGrow: 1, paddingBottom: 56 }}
        refreshControl={
          <RefreshControl
            refreshing={busy}
            onRefresh={load}
            tintColor={c.muted}
          />
        }
        ListHeaderComponent={
          <>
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
            <Search value={query} change={search} label="Search songs">
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={byName ? "Sort by newest" : "Sort by name"}
                style={{
                  minHeight: 44,
                  justifyContent: "center",
                  paddingHorizontal: 8,
                }}
                onPress={() => sort(!byName)}
              >
                <Txt role="footnote" weight="medium">
                  {byName ? "A–Z" : "Recent"}
                </Txt>
              </Pressable>
            </Search>
            {error ? (
              <EmptyState title="Open Vibe on that computer" detail={error}>
                <Button light label="Retry" on={load} />
              </EmptyState>
            ) : !busy && !items.length ? (
              <EmptyState
                title="No songs yet"
                detail="Create a song here or save a project on your computer."
              />
            ) : !busy && !results.length ? (
              <EmptyState
                title="No matching songs"
                detail="Try another name."
              />
            ) : null}
          </>
        }
        renderItem={({ item, index: i }) => (
          <View>
            <Row
              key={item.id}
              inset={74}
              last={i === results.length - 1}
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
                  <Txt weight="medium" numberOfLines={2}>
                    {item.name}
                  </Txt>
                  <Txt role="label" color={c.muted} style={{ marginTop: 2 }}>
                    {item.bpm} BPM
                    {duplicates.has(item.name)
                      ? " · " + new Date(item.updatedAt).toLocaleString()
                      : ""}
                  </Txt>
                </View>
                <Txt role="label" color={c.muted}>
                  {ago(item.updatedAt)}
                </Txt>
                {manage ? (
                  <View style={{ width: 28 }} />
                ) : (
                  <IconChevronRight size={16} color={c.muted} />
                )}
              </View>
            </Row>
            {/* Beside the row, not inside, so VoiceOver can reach both. */}
            {manage && (
              <View style={{ position: "absolute", right: 8, top: 8 }}>
                <SongMenu item={item} names={names} reload={load} />
              </View>
            )}
          </View>
        )}
      />
    </>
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
  const navRef = useNavigationContainerRef<Routes>();
  const [routeName, setRouteName] = useState("Songs");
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
        <PlaybackProvider>
          <View style={s.fill}>
            <NavigationContainer
              ref={navRef}
              onReady={() =>
                setRouteName(navRef.getCurrentRoute()?.name ?? "Songs")
              }
              onStateChange={() =>
                setRouteName(navRef.getCurrentRoute()?.name ?? "Songs")
              }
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
                    ...headerMark(width < 360 ? 72 : 82),
                  })}
                />
                <Stack.Screen
                  name="Thread"
                  component={Thread}
                  options={({ route }) => ({
                    title: route.params.title,
                    ...headerMark(width < 360 ? 66 : 76),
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
            {routeName === "Songs" && (
              <MiniPlayer
                onOpen={(activeSong) => {
                  if (navRef.isReady()) {
                    navRef.navigate("Song", {
                      id: activeSong.id,
                      name: activeSong.name,
                      revision: activeSong.revision,
                      bpm: activeSong.bpm,
                      updatedAt: activeSong.updatedAt,
                    });
                  }
                }}
              />
            )}
          </View>
        </PlaybackProvider>
      )}
    </SafeAreaProvider>
  );
}
