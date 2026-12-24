import { nativeJson, nativeStringFilter } from "../native-request";

const readInputPrice = nativeStringFilter("openbot_native_input_price_v1");

export const inputPrice = (provider: string, model: string): number | null =>
  JSON.parse(readInputPrice(nativeJson([provider, model])) ?? "null");
