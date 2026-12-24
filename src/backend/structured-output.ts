import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter, wellFormedJson } from "./native-request";

const { extractJsonObjectNative } = nativeInlineAdapter(
  "structured-output",
  "openbot_native_structured_output_v1",
).required;

export class StructuredOutputError extends Error {}

export function extractJsonObject(response: string): DynamicRecord {
  const object = extractJsonObjectNative(wellFormedJson(response));
  if (object === null) throw new StructuredOutputError("The provider returned no JSON object.");
  return object;
}
