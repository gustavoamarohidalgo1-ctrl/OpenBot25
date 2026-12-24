import { nativeAdapter } from "../native-request";

export const { withSchemaTypesNative: withSchemaTypes, nullStructuredItemPathsNative: nullStructuredItemPaths } =
  nativeAdapter("agent/schema-typed-arguments").required;
