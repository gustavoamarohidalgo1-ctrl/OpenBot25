import { nativeStringFilter, requireTruthyNative } from "./native-request";

const helpers = nativeStringFilter("openbot_native_browser_helpers_v1");
const helperValue = (request: object) => JSON.parse(requireTruthyNative(helpers(JSON.stringify(request)))).value;

export const keptSessionCookieExpiration = (nowMs: number): number => helperValue({ op: "cookieExpiration", nowMs });
export const headersKeepingSessionCookies = (
  headers: Record<string, string[]> | undefined,
): Record<string, string[]> | null => helperValue({ op: "cookieHeaders", headers: headers ?? null });
