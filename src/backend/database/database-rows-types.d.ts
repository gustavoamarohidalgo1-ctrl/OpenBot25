import protocol from "../../../native/openbot-native/protocol.json";

export type ColumnSet = Extract<keyof typeof protocol.responses, `columns.${string}`>;
