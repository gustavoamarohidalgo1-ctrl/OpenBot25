import { nativeInlineAdapter } from "./native-request";

const native = nativeInlineAdapter("browser-identity", "openbot_native_browser_identity_v1").required;
const MAX_ORIGINS = 500;

export const {
  sessionBrowserUserAgentNative: sessionBrowserUserAgent,
  clientHints: browserClientHints,
  highEntropyHints: browserHighEntropyClientHints,
} = native;

export const browserRequestUserAgent = (url: string, userAgent: string, electronVersion: string) =>
  native.browserRequestUserAgentNative({
    userAgent,
    electronVersion,
    hostname: URL.parse(url)?.hostname.replace(/\.+$/u, "") ?? null,
  });

export class BrowserHintRequests {
  readonly #hints = new Map<string, ReadonlySet<string>>();

  note(url: string, headers: Record<string, string[]> = {}): void {
    const origin = URL.parse(url)?.origin;
    const accepted = Object.entries(headers).find(([name]) => name.toLowerCase() === "accept-ch")?.[1];
    if (!origin || !accepted) return;
    const hints = accepted.flatMap((value) => value.split(",")).map((hint) => hint.trim().toLowerCase());
    this.#hints.delete(origin);
    if (!hints.some(Boolean)) return;
    this.#hints.set(origin, new Set(hints.filter(Boolean)));
    const [oldest] = this.#hints.keys();
    if (this.#hints.size > MAX_ORIGINS && oldest !== undefined) this.#hints.delete(oldest);
  }

  requested(url: string, page: string): ReadonlySet<string> | undefined {
    const origin = URL.parse(url)?.origin;
    return origin && URL.parse(page)?.origin === origin ? this.#hints.get(origin) : undefined;
  }
}
