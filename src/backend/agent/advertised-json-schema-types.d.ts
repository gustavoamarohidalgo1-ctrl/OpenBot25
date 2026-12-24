// biome-ignore-all format assist/source/organizeImports: compact token layout
export type JsonValue = null |boolean |number |string |JsonValue [] |JsonObject ;export interface JsonObject {[key : string ] : JsonValue ;}
