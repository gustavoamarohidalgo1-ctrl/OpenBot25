import { nativeInlineAdapter } from "../native-request";

const native = nativeInlineAdapter("workflows/flat-background", "openbot_native_flat_background_v1").required;

export function clearFlatBackground(pixels: Uint8Array, width: number, height: number): boolean {
  const { cleared, pixelsBase64 } = native.clearFlatBackground(width, height, Buffer.from(pixels).toString("base64"));
  if (cleared !== true) return false;
  const result = Buffer.from(String(pixelsBase64), "base64");
  if (result.length !== pixels.length) throw new Error("Native operation is unavailable.");
  pixels.set(result);
  return true;
}
