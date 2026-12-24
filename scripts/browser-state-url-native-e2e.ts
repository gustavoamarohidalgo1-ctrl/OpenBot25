import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isPersistableBrowserUrl, persistentBrowserUrl } from "../src/backend/browser-state";

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-state-url-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

const cases: readonly Case[] = [
  {
    name: "x-landing",
    run: () => persistentBrowserUrl("https://x.com/i/jf/onboarding/web"),
    expected: "https://x.com/",
  },
  {
    name: "x-landing-www",
    run: () => persistentBrowserUrl("https://www.x.com/i/jf/onboarding/web"),
    expected: "https://x.com/",
  },
  {
    name: "x-host-no",
    run: () => persistentBrowserUrl("https://example.com/i/jf/onboarding/web"),
    expected: "https://example.com/i/jf/onboarding/web",
  },
  {
    name: "x-normal",
    run: () => persistentBrowserUrl("https://x.com/home"),
    expected: "https://x.com/home",
  },
  {
    name: "popup-scrubs-params",
    run: () => persistentBrowserUrl("https://example.com/cb?code=abc&keep=1#state=xyz&frag=2", { popup: true }),
    expected: "https://example.com/cb?keep=1#frag=2",
  },
  {
    name: "popup-scrub",
    run: () => persistentBrowserUrl("https://example.com/cb?code=secret&keep=yes#state=abc", { popup: true }),
    expected: "https://example.com/cb?keep=yes",
  },
  {
    name: "popup-scrub-direct",
    run: () => persistentBrowserUrl("https://example.com/cb?access_token=t&keep=1#oauth_verifier=v", { popup: true }),
    expected: "https://example.com/cb?keep=1",
  },
  {
    name: "no-popup-keeps-params",
    run: () => persistentBrowserUrl("https://example.com/cb?code=abc&keep=1#state=xyz"),
    expected: "https://example.com/cb?code=abc&keep=1#state=xyz",
  },
  {
    name: "persistable-https",
    run: () => isPersistableBrowserUrl("https://example.com/"),
    expected: true,
  },
  {
    name: "persistable-http",
    run: () => isPersistableBrowserUrl("http://example.com/"),
    expected: true,
  },
  {
    name: "persistable-chrome",
    run: () => isPersistableBrowserUrl("chrome://settings"),
    expected: false,
  },
  {
    name: "persistable-garbage",
    run: () => isPersistableBrowserUrl("not a url"),
    expected: false,
  },
];

const results = cases.map(({ name, run, expected }) => {
  const actual = run();
  return { name, pass: isDeepStrictEqual(actual, expected), actual };
});

const failed = results.filter((entry) => !entry.pass);
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed: failed.length, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) throw new Error(`Cases failed: ${failed.map((entry) => entry.name).join(", ")}`);
