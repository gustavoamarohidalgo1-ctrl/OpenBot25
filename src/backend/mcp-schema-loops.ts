import { nativeInlineAdapter, nativeJson } from "./native-request";

const { hasSchemaLoopNative } = nativeInlineAdapter(
  "mcp-schema-loops",
  "openbot_native_mcp_schema_loops_v1",
).required;

export const hasSchemaLoop = (schema: unknown): boolean => hasSchemaLoopNative(nativeJson(schema ?? null));
