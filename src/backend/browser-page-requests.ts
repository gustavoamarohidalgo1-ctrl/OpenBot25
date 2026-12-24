import type { ContentsRequests, PageRequestDetails, PageRequestState } from "./browser-page-requests-types";
import { nativeInlineAdapter } from "./native-request";

const native = nativeInlineAdapter("browser-page-requests", "openbot_native_browser_page_requests_v1").required;
const MAX_ENTRIES = 256;

const finishedRows = (finished: ReadonlyMap<string, number>) =>
  [...finished].map(([url, finishedAt]) => ({ url, finishedAt }));

export class BrowserPageRequests {
  readonly #contents = new Map<number, ContentsRequests>();

  started({ webContentsId, resourceType, id, url }: PageRequestDetails): void {
    if (!native.browserPageWorkNative(resourceType) || webContentsId === undefined) return;
    const requests = this.#contents.get(webContentsId) ?? { open: new Map(), finished: new Map(), changedAt: 0 };
    this.#contents.set(webContentsId, requests);
    const { open } = requests;
    const now = Date.now();
    if (open.size > MAX_ENTRIES) {
      const rows = [...open].map(([openId, { startedAt }]) => ({ id: openId, startedAt }));
      for (const old of native.browserPruneOpenNative(rows, now)) open.delete(old);
    }
    open.set(id, { url, startedAt: now });
    requests.changedAt = now;
  }

  ended({ webContentsId, id }: PageRequestDetails): void {
    const requests = webContentsId === undefined ? undefined : this.#contents.get(webContentsId);
    const request = requests?.open.get(id);
    if (!requests || !request) return;
    const { open, finished } = requests;
    const now = Date.now();
    open.delete(id);
    finished.set(request.url, now);
    requests.changedAt = now;
    if (finished.size > MAX_ENTRIES)
      for (const url of native.browserPruneFinishedNative(finishedRows(finished), now)) finished.delete(url);
  }

  forget(webContentsId: number): void {
    this.#contents.delete(webContentsId);
  }

  state(webContentsId: number, since: number): PageRequestState {
    const requests = this.#contents.get(webContentsId);
    if (!requests) return { pending: 0, changedAt: 0 };
    const { open, finished, changedAt } = requests;
    return {
      pending: native.browserPendingCountNative([...open.values()], finishedRows(finished), since),
      changedAt,
    };
  }
}
