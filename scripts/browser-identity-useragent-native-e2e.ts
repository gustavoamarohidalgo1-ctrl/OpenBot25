import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { browserClientHints, browserHighEntropyClientHints, browserRequestUserAgent, sessionBrowserUserAgent } from "../src/backend/browser-identity";
import type { BrowserHintSystem } from "../src/backend/browser-identity-types";
import { nativeInlineAdapter } from "../src/backend/native-request";

const identityNative = nativeInlineAdapter("browser-identity", "openbot_native_browser_identity_v1").api;
const browserClientHintsNative = identityNative.clientHints;
const browserHighEntropyClientHintsNative = identityNative.highEntropyHints;

const sessionBrowserUserAgentNative = nativeInlineAdapter("browser-identity","openbot_native_browser_identity_v1").required.sessionBrowserUserAgentNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-identity-useragent-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const EXPECTED: Readonly<Record<string, unknown>> = {
  "session-ua-0": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36",
  "session-ua-1": "Mozilla/5.0 Chrome/136.0.0.0 Safari/537.36",
  "session-ua-2": "A B C",
  "session-ua-3": "Electron/9.9",
  "session-ua-4": "A ",
  "session-ua-5": "(X11; Linux x86_64) Chrome/120.0.0.0",
  "session-ua-6": "Chrome/abc",
  "session-ua-7": "Chrome/12.",
  "session-ua-8": "Chrome/12.34.56 (X11; Linux foo;bar)",
  "session-ua-9": "no-change agent",
  "session-ua-10": "",
  "session-ua-11": "X\nY",
  "session-ua-12": "(X11; Linux x86_64; rv:1.0)",
  "request-ua-0": "Mozilla/5.0 Chrome/136.0.0.0 Electron/34.0.0 Safari/537.36",
  "request-ua-1": "Mozilla/5.0 Chrome/136.0.0.0 Safari/537.36",
  "request-ua-2": "Mozilla/5.0 Chrome/136.0.0.0",
  "request-ua-3": "Mozilla/5.0 Chrome/136.0.0.0 Electron/35.1.2",
  "request-ua-4": "Mozilla/5.0 Safari/537.36",
  "client-hints-wired-0": {"Sec-CH-UA":"\"Not.A/Brand\";v=\"99\", \"Chromium\";v=\"136\"","Sec-CH-UA-Mobile":"?0","Sec-CH-UA-Platform":"\"macOS\""},
  "client-hints-wired-1": {"Sec-CH-UA":"\"Chromium\";v=\"135\", \"Not-A.Brand\";v=\"8\"","Sec-CH-UA-Mobile":"?0","Sec-CH-UA-Platform":"\"Windows\""},
  "client-hints-wired-2": {"Sec-CH-UA":"\"Not_A Brand\";v=\"8\", \"Chromium\";v=\"120\"","Sec-CH-UA-Mobile":"?0","Sec-CH-UA-Platform":"\"Linux\""},
  "client-hints-wired-3": {"Sec-CH-UA":"\"Chromium\";v=\"NaN\", \"NotundefinedAundefinedBrand\";v=\"undefined\"","Sec-CH-UA-Mobile":"?0","Sec-CH-UA-Platform":"\"macOS\""},
  "client-hints-wired-4": {"Sec-CH-UA":"\"Chromium\";v=\"NaN\", \"NotundefinedAundefinedBrand\";v=\"undefined\"","Sec-CH-UA-Mobile":"?0","Sec-CH-UA-Platform":"\"Linux\""},
  "client-hints-wired-5": {"Sec-CH-UA":"\"Not=A?Brand\";v=\"24\", \"Chromium\";v=\"140\"","Sec-CH-UA-Mobile":"?0","Sec-CH-UA-Platform":"\"Windows\""},
  "client-hints-wired-6": {"Sec-CH-UA":"\"Chromium\";v=\"-5\", \"NotundefinedAundefinedBrand\";v=\"undefined\"","Sec-CH-UA-Mobile":"?0","Sec-CH-UA-Platform":"\"Linux\""},
  "high-entropy-wired-0": {"Sec-CH-UA-Full-Version-List":"\"Not.A/Brand\";v=\"99.0.0.0\", \"Chromium\";v=\"136.0.0.0\"","Sec-CH-UA-Full-Version":"\"136.0.0.0\"","Sec-CH-UA-Model":"\"\"","Sec-CH-UA-WoW64":"?0","Sec-CH-UA-Form-Factors":"\"Desktop\"","Sec-CH-UA-Arch":"\"arm\"","Sec-CH-UA-Bitness":"\"64\"","Sec-CH-UA-Platform-Version":"\"14.2.1\""},
  "high-entropy-wired-1": {"Sec-CH-UA-Full-Version-List":"\"Chromium\";v=\"135.0.0.0\", \"Not-A.Brand\";v=\"8.0.0.0\"","Sec-CH-UA-Full-Version":"\"135.0.0.0\"","Sec-CH-UA-Model":"\"\"","Sec-CH-UA-WoW64":"?0","Sec-CH-UA-Form-Factors":"\"Desktop\"","Sec-CH-UA-Arch":"\"x86\"","Sec-CH-UA-Bitness":"\"64\"","Sec-CH-UA-Platform-Version":"\"14.0.0\""},
  "high-entropy-wired-2": {"Sec-CH-UA-Full-Version-List":"\"Not.A/Brand\";v=\"99.0.0.0\", \"Chromium\";v=\"136.0.0.0\"","Sec-CH-UA-Full-Version":"\"136.0.0.0\"","Sec-CH-UA-Model":"\"\"","Sec-CH-UA-WoW64":"?0","Sec-CH-UA-Form-Factors":"\"Desktop\"","Sec-CH-UA-Platform-Version":"\"14.09.01\""},
  "high-entropy-wired-3": {"Sec-CH-UA-Full-Version-List":"\"Not.A/Brand\";v=\"99.0.0.0\", \"Chromium\";v=\"136.0.0.0\"","Sec-CH-UA-Full-Version":"\"136.0.0.0\"","Sec-CH-UA-Model":"\"\"","Sec-CH-UA-WoW64":"?0","Sec-CH-UA-Form-Factors":"\"Desktop\"","Sec-CH-UA-Arch":"\"x86\"","Sec-CH-UA-Bitness":"\"64\"","Sec-CH-UA-Platform-Version":"\"\""},
  "high-entropy-wired-4": {"Sec-CH-UA-Full-Version-List":"\"Not.A/Brand\";v=\"99.0.0.0\", \"Chromium\";v=\"136.0.0.0\"","Sec-CH-UA-Full-Version":"\"136.0.0.0\"","Sec-CH-UA-Model":"\"\"","Sec-CH-UA-WoW64":"?0","Sec-CH-UA-Form-Factors":"\"Desktop\"","Sec-CH-UA-Arch":"\"x86\"","Sec-CH-UA-Bitness":"\"64\""},
  "high-entropy-wired-5": {"Sec-CH-UA-Full-Version-List":"\"Chromium\";v=\"abc\", \"NotundefinedAundefinedBrand\";v=\"undefined.0.0.0\"","Sec-CH-UA-Full-Version":"\"abc\"","Sec-CH-UA-Model":"\"\"","Sec-CH-UA-WoW64":"?0","Sec-CH-UA-Form-Factors":"\"Desktop\"","Sec-CH-UA-Arch":"\"arm\"","Sec-CH-UA-Bitness":"\"64\""},
  "high-entropy-wired-6": {"Sec-CH-UA-Full-Version-List":"\"Not.A/Brand\";v=\"99.0.0.0\", \"Chromium\";v=\"136.0.0.0\"","Sec-CH-UA-Full-Version":"\"136.0.0.0\"","Sec-CH-UA-Model":"\"\"","Sec-CH-UA-WoW64":"?0","Sec-CH-UA-Form-Factors":"\"Desktop\"","Sec-CH-UA-Arch":"\"arm\"","Sec-CH-UA-Bitness":"\"64\"","Sec-CH-UA-Platform-Version":"\"15.0.0\""},
};

function check(name: string, run: () => unknown): void {
  results.push({ name, pass: Object.hasOwn(EXPECTED, name) && JSON.stringify(run()) === JSON.stringify(EXPECTED[name]) });
}

const sessionCases: readonly string[] = [
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36 Electron/34.0.0",
  "Mozilla/5.0 Chrome/136.123.456.27 Safari/537.36",
  "A OpenBot/1.0 B Electron/2.0 C",
  "Electron/9.9",
  "A  Electron/1.0",
  "(X11; Linux aarch64) Chrome/120.1.2",
  "Chrome/abc",
  "Chrome/12.",
  "Chrome/12.34.56 (X11; Linux foo;bar)",
  "no-change agent",
  "",
  "X\tElectron/1.0\nY OpenBot/2.0",
  "(X11; Linux x86_64; rv:1.0)",
];
for (const [index, userAgent] of sessionCases.entries()) {
  check(`session-ua-${index}`, () => sessionBrowserUserAgent(userAgent));
}

const requestCases: Array<{ readonly url: string; readonly userAgent: string; readonly electronVersion: string }> = [
  {
    url: "https://accounts.google.com/signin",
    userAgent: "Mozilla/5.0 Chrome/136.0.0.0 Safari/537.36 Electron/34.0.0",
    electronVersion: "34.0.0",
  },
  {
    url: "https://example.com/page",
    userAgent: "Mozilla/5.0 Chrome/136.0.0.0 Safari/537.36",
    electronVersion: "34.0.0",
  },
  {
    url: "not a url",
    userAgent: "Mozilla/5.0 Chrome/136.0.0.0",
    electronVersion: "34.0.0",
  },
  {
    url: "https://accounts.google.com./signin",
    userAgent: "Mozilla/5.0 Chrome/136.0.0.0",
    electronVersion: "35.1.2",
  },
  {
    url: "https://accounts.google.com/signin",
    userAgent: "Mozilla/5.0 Safari/537.36",
    electronVersion: "34.0.0",
  },
];
for (const [index, entry] of requestCases.entries()) {
  check(`request-ua-${index}`, () => browserRequestUserAgent(entry.url, entry.userAgent, entry.electronVersion));
}

const GREASE_CHARACTERS_ORACLE = [" ", "(", ":", "-", ".", "/", ")", ";", "=", "?", "_"] as const;
const GREASE_VERSIONS_ORACLE = ["8", "99", "24"] as const;

function brandOracle(chromeVersion: string, full: boolean): string {
  const majorVersion = Number.parseInt(chromeVersion, 10);
  const greaseVersion = GREASE_VERSIONS_ORACLE[majorVersion % GREASE_VERSIONS_ORACLE.length];
  const grease = `"Not${GREASE_CHARACTERS_ORACLE[majorVersion % GREASE_CHARACTERS_ORACLE.length]}A${
    GREASE_CHARACTERS_ORACLE[(majorVersion + 1) % GREASE_CHARACTERS_ORACLE.length]
  }Brand";v="${full ? `${greaseVersion}.0.0.0` : greaseVersion}"`;
  const chromium = `"Chromium";v="${full ? chromeVersion : majorVersion}"`;
  return majorVersion % 2 === 0 ? `${grease}, ${chromium}` : `${chromium}, ${grease}`;
}

function clientHintsOracle(chromeVersion: string, platform: string): Record<string, string> {
  const platformName = platform === "darwin" ? "macOS" : platform === "win32" ? "Windows" : "Linux";
  return {
    "Sec-CH-UA": brandOracle(chromeVersion, false),
    "Sec-CH-UA-Mobile": "?0",
    "Sec-CH-UA-Platform": `"${platformName}"`,
  };
}

const hintsCases: Array<{ readonly chromeVersion: string; readonly platform: NodeJS.Platform }> = [
  { chromeVersion: "136.0.0.0", platform: "darwin" },
  { chromeVersion: "135.2.3", platform: "win32" },
  { chromeVersion: "120", platform: "linux" },
  { chromeVersion: "abc", platform: "darwin" },
  { chromeVersion: "", platform: "freebsd" },
  { chromeVersion: "  140.0", platform: "win32" },
  { chromeVersion: "-5.1", platform: "linux" },
];
for (const [index, entry] of hintsCases.entries()) {
  const native = browserClientHintsNative(entry.chromeVersion, entry.platform);
  results.push({
    name: `client-hints-${index}`,
    pass:
      native !== undefined &&
      JSON.stringify(native) === JSON.stringify(clientHintsOracle(entry.chromeVersion, entry.platform)),
  });
  check(`client-hints-wired-${index}`, () => browserClientHints(entry.chromeVersion, entry.platform));
}

function highEntropyOracle(system: BrowserHintSystem): Record<string, string> {
  const hints: Record<string, string> = {
    "Sec-CH-UA-Full-Version-List": brandOracle(system.chromeVersion, true),
    "Sec-CH-UA-Full-Version": `"${system.chromeVersion}"`,
    "Sec-CH-UA-Model": '""',
    "Sec-CH-UA-WoW64": "?0",
    "Sec-CH-UA-Form-Factors": '"Desktop"',
  };
  const arch = system.arch === "arm64" ? "arm" : system.arch === "x64" ? "x86" : undefined;
  if (arch) {
    hints["Sec-CH-UA-Arch"] = `"${arch}"`;
    hints["Sec-CH-UA-Bitness"] = '"64"';
  }
  const numbers = /^(\d+)(?:\.(\d+))?(?:\.(\d+))?/u.exec(system.systemVersion);
  if (system.platform === "linux") hints["Sec-CH-UA-Platform-Version"] = '""';
  else if (numbers && system.platform === "darwin") {
    hints["Sec-CH-UA-Platform-Version"] = `"${numbers[1]}.${numbers[2] ?? 0}.${numbers[3] ?? 0}"`;
  }
  return hints;
}

const highEntropyCases: BrowserHintSystem[] = [
  { chromeVersion: "136.0.0.0", platform: "darwin", arch: "arm64", systemVersion: "14.2.1" },
  { chromeVersion: "135.0.0.0", platform: "darwin", arch: "x64", systemVersion: "14" },
  { chromeVersion: "136.0.0.0", platform: "darwin", arch: "ia32", systemVersion: "14.09.01" },
  { chromeVersion: "136.0.0.0", platform: "linux", arch: "x64", systemVersion: "6.8.0" },
  { chromeVersion: "136.0.0.0", platform: "win32", arch: "x64", systemVersion: "10.0.19045" },
  { chromeVersion: "abc", platform: "darwin", arch: "arm64", systemVersion: "abc" },
  { chromeVersion: "136.0.0.0", platform: "darwin", arch: "arm64", systemVersion: "15." },
];
for (const [index, entry] of highEntropyCases.entries()) {
  const native = browserHighEntropyClientHintsNative(entry);
  results.push({
    name: `high-entropy-${index}`,
    pass: native !== undefined && JSON.stringify(native) === JSON.stringify(highEntropyOracle(entry)),
  });
  check(`high-entropy-wired-${index}`, () => browserHighEntropyClientHints(entry));
}

results.push({
  name: "direct-session",
  pass: sessionBrowserUserAgentNative("A Chrome/120.1.2 Electron/9.9") === "A Chrome/120.0.0.0",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} browser-identity case(s) differ. See ${join(outDir, "report.json")}`);
}
