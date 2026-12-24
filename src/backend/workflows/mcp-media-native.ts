import { nativeAdapter, requireNative } from "../native-request";

const { required, select } = nativeAdapter("workflows/mcp-media");
export const operations = required;

export const mediaText = (value: unknown) =>
  typeof value === "string" ? requireNative(select("nullableText", { op: "mediaText", text: value }, "text")) : null;

export const mediaReason = (value: unknown) =>
  typeof value === "string"
    ? requireNative(select("nullableText", { op: "mediaReason", text: value }, "reason"))
    : null;

export const isHttps = (value: string) => requireNative(select("boolean", { op: "isHttps", value }, "https"));

export const creditCount = (value: unknown) =>
  Number.isFinite(value) ? requireNative(select("nullableNumber", { op: "creditCount", value }, "count")) : null;
