import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { Effect } from "effect";
import { snapshotOutput } from "./browser-snapshot-native";
import type { BrowserTabSession, RawBrowserStateFile, StoredBrowserStateV2 } from "./browser-state-types";
export type { BrowserTabOwner, BrowserTabSession, StoredBrowserStateV2, StoredBrowserTab } from "./browser-state-types";
import { nativeAdapter, nativeInlineAdapter } from "./native-request";
import { readVersionedJsonFile, type VersionedJsonFormat } from "./versioned-json-store";

const shapes = nativeInlineAdapter("browser-state-shapes", "openbot_native_browser_state_shapes_v1").required;
const urls = nativeAdapter("browser-state-url").required;

export const browserTabPartition = (session: BrowserTabSession) =>
  shapes.browserTabPartitionNative(session.kind, session.kind === "agent" ? session.key : session.profileId);

export const storedSessionFields = (session: BrowserTabSession | undefined) => shapes.sessionFields(session ?? null);

export const {
  agentBrowserSessionKeyNative: agentBrowserSessionKey,
  defaultBrowserEnvironmentNative: defaultBrowserEnvironment,
} = shapes;

export function persistentBrowserUrl(value: string, { popup = false }: { popup?: boolean } = {}): string {
  const url = new URL(value);
  if (urls.isXOnboardingLandingNative(url.hostname, url.pathname)) return "https://x.com/";
  if (popup) {
    url.username = "";
    url.password = "";
    const scrubbed = urls.popupScrubNative([...url.searchParams], [...new URLSearchParams(url.hash.slice(1))]);
    url.search = new URLSearchParams(scrubbed.search).toString();
    if (scrubbed.changed) url.hash = new URLSearchParams(scrubbed.fragment).toString();
  }
  return url.toString();
}

export const isPersistableBrowserUrl = (value: string) =>
  urls.isPersistableDecisionNative(URL.canParse(value) ? new URL(value).protocol : null);

const STATE_FORMAT: VersionedJsonFormat<RawBrowserStateFile> = {
  current: 2,
  releases: { 1: (file) => ({ file, version: 1 }), 2: (file) => ({ file, version: 2 }) },
};

export const readBrowserState = Effect.fn("Browser.readState")(function* (path: string) {
  const { value, writePath } = yield* readVersionedJsonFile(path, STATE_FORMAT);
  if (!value) {
    const empty: StoredBrowserStateV2 = { version: 2, activeTabId: null, tabs: [] };
    return { state: empty, writePath };
  }
  const { state }: { state: StoredBrowserStateV2 } = JSON.parse(
    snapshotOutput("storedBrowserState", {
      ...value,
      identifierLimit: INPUT_LIMITS.identifier,
      browserUrlLimit: INPUT_LIMITS.browserUrl,
      browserDimension: INPUT_LIMITS.browserDimension,
    }),
  );
  const tabs = state.tabs.map((tab) => ({ ...tab, url: persistentBrowserUrl(tab.url) }));
  return { state: { ...state, tabs }, writePath };
});
