import { createHash } from "node:crypto";
import scripts from "../../native/openbot-native/browser.json";
import type { Inputs, Script } from "./native-browser-script-types";
import { nativeStringFilter, requireNative } from "./native-request";

const render = nativeStringFilter("openbot_native_browser_script_v1");
const checksum = createHash("sha256").update(JSON.stringify(scripts)).digest("hex");

export function browserScript<K extends Script>(name: K, ...args: Inputs[K]): string;
export function browserScript(name: Script, ...args: (string | number | boolean)[]): string {
  return requireNative(render(JSON.stringify([checksum, name, args.map(String)])) ?? undefined);
}
