import { Platform, Settings } from "react-native";
import * as native from "../modules/vibe-connect/src";
import { demoCall, type RequestData } from "./demo";
const forced = !native.available || process.env.EXPO_PUBLIC_VIBE_DEMO === "1";
export let demo =
  forced || Boolean(Platform.OS === "ios" && Settings.get("vibeDemo"));
let paired = true;
let capabilities: string[] = [];
export function advertised(values?: string[]) {
  capabilities = values ?? [];
}
export function supports(
  feature:
    | "voice"
    | "lyrics"
    | "chords"
    | "inserts"
    | "usage"
    | "rack"
    | "reading"
    | "takes"
    | "undo"
    | "songs"
    | "queue"
    | "master"
    | "together",
) {
  return demo
    ? feature !== "voice" && feature !== "reading"
    : capabilities.includes(feature + ".1");
}
import type { Song } from "./state";
import { forget } from "./savedDrafts";

const recent = new Map<string, Song>();
export function remember(song: Song) {
  recent.delete(song.id);
  recent.set(song.id, song);
  if (recent.size > 4) recent.delete(recent.keys().next().value!);
}
export const cachedSong = (id: string) => recent.get(id);
export async function diskSong(id: string) {
  if (demo) return;
  return (await native.call<{ song?: Song }>({ type: "core.cachedSong", id }))
    .song;
}
export function setDemo(on: boolean) {
  if (Platform.OS === "ios") Settings.set({ vibeDemo: on });
  advertised();
  recent.clear();
  demo = forced || on;
  paired = on;
}
export const status = async () => (demo ? { paired } : native.status());
export const pair = async (code: string) => {
  advertised();
  recent.clear();
  if (forced) setDemo(true);
  else await native.pair(code);
};
export const unlink = async () => {
  advertised();
  recent.clear();
  forget();
  if (demo) setDemo(false);
  else await native.unlink();
};
export const call = <T>(request: Omit<RequestData, "id"> & { id?: string }) =>
  demo
    ? demoCall<T>({ id: "", ...request })
    : native.call<T>(
        request.type === "preview" || request.type === "snippet"
          ? { ...request, accept: ["flac", "wav"] }
          : request,
      );
