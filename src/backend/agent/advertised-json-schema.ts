import { z } from "zod";
import { nativeDocument, nativeStringFilter, requireNative } from "../native-request";
import type { JsonObject } from "./advertised-json-schema-types";

const compactSchema = nativeStringFilter("openbot_native_advertised_json_schema_v1");

export const advertisedJsonSchema = (schema: z.ZodType): JsonObject =>
  requireNative(
    nativeDocument<JsonObject>(
      "object",
      compactSchema(JSON.stringify(z.toJSONSchema(schema, { target: "draft-7", unrepresentable: "any" }))),
    ),
  );
