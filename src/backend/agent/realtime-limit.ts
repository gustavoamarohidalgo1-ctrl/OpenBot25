import { nativeLibrary, requireNative } from "../native-request";

const callNative = nativeLibrary("agent/realtime-limit");

export const hasZeroRealtimeLimit = (): boolean =>
  process.platform === "linux" && requireNative(callNative.select("boolean", { op: "hasZeroRealtimeLimit" }));
