import { Platform, Settings } from "react-native";
import { draftKey, readDrafts, withDraft, type Drafts } from "./drafts";

const KEY = "vibeDrafts";
let all: Drafts =
  Platform.OS === "ios" ? readDrafts(Settings.get(KEY)) : {};
let timer: ReturnType<typeof setTimeout> | undefined;
function keep() {
  clearTimeout(timer);
  timer = undefined;
  if (Platform.OS === "ios") Settings.set({ [KEY]: all });
}
export const read = (song: string, thread: string | null) =>
  all[draftKey(song, thread)] ?? "";
export function write(song: string, thread: string | null, text: string) {
  if (read(song, thread) === text) return;
  all = withDraft(all, draftKey(song, thread), text);
  clearTimeout(timer);
  timer = setTimeout(keep, 400);
}
/** Drafts belong to the computer this phone was linked to. */
export function forget() {
  all = {};
  keep();
}
