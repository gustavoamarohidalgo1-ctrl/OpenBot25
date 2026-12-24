import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { BrowserPageRequests } from "../src/backend/browser-page-requests";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserPageWorkNative = nativeInlineAdapter("browser-page-requests","openbot_native_browser_page_requests_v1").api.browserPageWorkNative;
const browserPendingCountNative = nativeInlineAdapter("browser-page-requests","openbot_native_browser_page_requests_v1").api.browserPendingCountNative;
const browserPruneFinishedNative = nativeInlineAdapter("browser-page-requests","openbot_native_browser_page_requests_v1").api.browserPruneFinishedNative;
const browserPruneOpenNative = nativeInlineAdapter("browser-page-requests","openbot_native_browser_page_requests_v1").api.browserPruneOpenNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-page-requests-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

interface WorkCase {
  readonly name: string;
  readonly resourceType: string;
  readonly expected: boolean;
}

const workCases: WorkCase[] = [
  { name: "main-frame", resourceType: "mainFrame", expected: true },
  { name: "sub-frame", resourceType: "subFrame", expected: true },
  { name: "xhr", resourceType: "xhr", expected: true },
  { name: "image", resourceType: "image", expected: false },
  { name: "script", resourceType: "script", expected: false },
  { name: "empty", resourceType: "", expected: false },
];

for (const entry of workCases) {
  const native = browserPageWorkNative(entry.resourceType);
  record(`work:${entry.name}`, native === entry.expected, native !== undefined);
}

interface PendingCase {
  readonly name: string;
  readonly open: readonly { readonly url: string; readonly startedAt: number }[];
  readonly finished: readonly { readonly url: string; readonly finishedAt: number }[];
  readonly since: number;
  readonly expected: number;
}

const pendingCases: PendingCase[] = [
  { name: "empty", open: [], finished: [], since: 1000, expected: 0 },
  {
    name: "before-since-skipped",
    open: [{ url: "https://a.test/", startedAt: 500 }],
    finished: [],
    since: 1000,
    expected: 0,
  },
  {
    name: "at-since-counted",
    open: [{ url: "https://a.test/", startedAt: 1000 }],
    finished: [],
    since: 1000,
    expected: 1,
  },
  {
    name: "same-media-finished-before-start",
    open: [{ url: "https://a.test/app.js", startedAt: 2000 }],
    finished: [{ url: "https://a.test/app.js", finishedAt: 1500 }],
    since: 1000,
    expected: 0,
  },
  {
    name: "finished-at-start",
    open: [{ url: "https://a.test/app.js", startedAt: 2000 }],
    finished: [{ url: "https://a.test/app.js", finishedAt: 2000 }],
    since: 1000,
    expected: 0,
  },
  {
    name: "finished-after-start-still-pending",
    open: [{ url: "https://a.test/app.js", startedAt: 2000 }],
    finished: [{ url: "https://a.test/app.js", finishedAt: 2500 }],
    since: 1000,
    expected: 1,
  },
  {
    name: "finished-before-since-ignored",
    open: [{ url: "https://a.test/app.js", startedAt: 2000 }],
    finished: [{ url: "https://a.test/app.js", finishedAt: 500 }],
    since: 1000,
    expected: 1,
  },
  {
    name: "different-url-not-suppressed",
    open: [{ url: "https://a.test/one", startedAt: 2000 }],
    finished: [{ url: "https://a.test/two", finishedAt: 1500 }],
    since: 1000,
    expected: 1,
  },
  {
    name: "mixed-count",
    open: [
      { url: "https://a.test/1", startedAt: 2000 },
      { url: "https://a.test/2", startedAt: 900 },
      { url: "https://a.test/3", startedAt: 3000 },
    ],
    finished: [{ url: "https://a.test/1", finishedAt: 1500 }],
    since: 1000,
    expected: 1,
  },
];

for (const entry of pendingCases) {
  const native = browserPendingCountNative(entry.open, entry.finished, entry.since);
  record(`pending:${entry.name}`, native === entry.expected, native !== undefined);
}

record(
  "open-prune:keep-window-boundary",
  JSON.stringify(
    browserPruneOpenNative(
      [
        { id: 1, startedAt: 0 },
        { id: 2, startedAt: 1 },
      ],
      60_001,
    ),
  ) === "[1]",
  true,
);
record(
  "open-prune:entry-order",
  JSON.stringify(
    browserPruneOpenNative(
      [
        { id: 9, startedAt: 0 },
        { id: 3, startedAt: 0 },
        { id: 7, startedAt: 100_000 },
      ],
      100_000,
    ),
  ) === "[9,3]",
  true,
);
record(
  "finished-prune:age-removal",
  JSON.stringify(
    browserPruneFinishedNative(
      [
        { url: "https://a.test/old", finishedAt: 0 },
        { url: "https://a.test/fresh", finishedAt: 90_000 },
      ],
      100_000,
    ),
  ) === '["https://a.test/old"]',
  true,
);

{
  const entries = Array.from({ length: 260 }, (_unused, index) => ({
    url: `https://a.test/${index}`,
    finishedAt: 100_000,
  }));
  const native = browserPruneFinishedNative(entries, 100_000);
  record(
    "finished-prune:cap-excess",
    native !== undefined &&
      native.length === 132 &&
      native[0] === "https://a.test/0" &&
      native[131] === "https://a.test/131",
    native !== undefined,
  );
}

{
  const entries = Array.from({ length: 256 }, (_unused, index) => ({
    url: `https://a.test/${index}`,
    finishedAt: 100_000,
  }));
  const native = browserPruneFinishedNative(entries, 100_000);
  record("finished-prune:at-cap-noop", native !== undefined && native.length === 0, native !== undefined);
}

record(
  "pending-nan-fallback",
  browserPendingCountNative([{ url: "https://a.test/", startedAt: Number.NaN }], [], 0) === undefined,
  false,
);
record(
  "pending-nonascii",
  browserPendingCountNative([{ url: "https://café.test/", startedAt: 0 }], [], 0) === 1,
  true,
);

{
  const requests = new BrowserPageRequests();
  const before = Date.now();
  requests.started({ id: 1, url: "https://a.test/main", resourceType: "mainFrame", webContentsId: 7 });
  requests.started({ id: 2, url: "https://a.test/img.png", resourceType: "image", webContentsId: 7 });
  requests.started({ id: 3, url: "https://a.test/other", resourceType: "xhr", webContentsId: 7 });
  const afterStart = requests.state(7, 0);
  record(
    "wired:started-filter-and-count",
    afterStart.pending === 2 && afterStart.changedAt >= before && afterStart.changedAt <= Date.now(),
    true,
  );
  requests.ended({ id: 1, url: "https://a.test/main", resourceType: "mainFrame", webContentsId: 7 });
  const afterEnd = requests.state(7, 0);
  record("wired:ended-decrements", afterEnd.pending === 1, true);
  const recent = requests.state(7, afterEnd.changedAt + 1);
  record("wired:since-window", recent.pending === 0, true);
  requests.forget(7);
  const forgotten = requests.state(7, 0);
  record("wired:forget-clears", forgotten.pending === 0 && forgotten.changedAt === 0, true);
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} browser page requests case(s) differ. See ${join(outDir, "report.json")}`);
}
