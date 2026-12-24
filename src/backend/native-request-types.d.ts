import adapters from "../../native/openbot-native/adapters.json";

export type RequestMode = "ascii" | "ascii_slack" | "ascii_telegram" | "utf8_growing";
export type Adapter = keyof typeof adapters;
export interface OperationRules {
  readonly preflight?: Readonly<Record<string, unknown>>;
  readonly slots?: Readonly<Record<string, object>>;
}
