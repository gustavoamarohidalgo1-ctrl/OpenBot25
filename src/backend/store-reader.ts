import { databaseRequest } from "./native-process-reply";

export interface StoreReaderSource {
  readonly databasePath: string;
  readonly nativePath: string;
}

export const readInStoreProcess = <Value>(
  source: StoreReaderSource,
  label: string,
  operation: string,
  input: readonly unknown[],
  outputLimitMib?: number,
) =>
  databaseRequest(source, label, { operation: `reading.${operation}`, input }, (value: Value) => value, outputLimitMib);
