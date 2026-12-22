import { Platform, Settings } from "react-native";
import * as native from "../modules/vibe-connect/src";
import { demoCall, type RequestData } from "./demo";
const forced = !native.available || process.env.EXPO_PUBLIC_VIBE_DEMO === "1";
export let demo =
  forced || Boolean(Platform.OS === "ios" && Settings.get("vibeDemo"));
let paired = true;
let consent = Platform.OS === "ios" && Boolean(Settings.get("producerConsent"));
/** Whether this phone may send Producer messages. The demo never leaves the phone. */
export const consented = () => demo || consent;
export function giveConsent() {
  consent = true;
  if (Platform.OS === "ios") Settings.set({ producerConsent: true });
}
export function setDemo(on: boolean) {
  if (Platform.OS === "ios") Settings.set({ vibeDemo: on });
  demo = forced || on;
  paired = on;
}
export const status = async () => (demo ? { paired } : native.status());
export const pair = async (code: string) => {
  if (forced) setDemo(true);
  else await native.pair(code);
};
export const unlink = async () => {
  if (demo) setDemo(false);
  else await native.unlink();
};
export const call = <T>(request: Omit<RequestData, "id"> & { id?: string }) =>
  demo ? demoCall<T>({ id: "", ...request }) : native.call<T>(request);
