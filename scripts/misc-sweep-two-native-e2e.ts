import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const callNative1 = nativeAdapter("messaging/slack/slack-events");
const operations = callNative1.api;

const slackEventsOps = operations;


const isOtherOpenBotPostNative = nativeAdapter("messaging/whatsapp/whatsapp-loop-guard").api.isOtherOpenBotPostNative;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-two-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "inbound-files",
  parsed(
    slackEventsOps.inboundFilesNative([
      {
        id: "f1",
        url_private_download: "https://files.example.com/f1",
        name: "a.png",
        mimetype: "image/png",
        size: 12,
      },
      { id: "f2", url_private_download: "https://files.example.com/f2" },
      { id: "f3" },
      "junk",
    ]),
  ),
  [
    { id: "f1", name: "a.png", mimeType: "image/png", size: 12, url: "https://files.example.com/f1" },
    { id: "f2", name: "f2", mimeType: "application/octet-stream", size: 0, url: "https://files.example.com/f2" },
  ],
);

push(
  results,
  "other-post-menu",
  isOtherOpenBotPostNative({
    trimmed: "please stop\n\nMENU",
    spacerMatch: false,
    posts: ["known post"],
    namedPostMatch: false,
    failureReason: false,
    menus: ["\n\nMENU"],
  }),
  true,
);
push(
  results,
  "other-post-known",
  isOtherOpenBotPostNative({
    trimmed: "known post",
    spacerMatch: false,
    posts: ["known post"],
    namedPostMatch: false,
    failureReason: false,
    menus: [],
  }),
  true,
);
push(
  results,
  "other-post-none",
  isOtherOpenBotPostNative({
    trimmed: "hello there",
    spacerMatch: false,
    posts: ["known post"],
    namedPostMatch: false,
    failureReason: false,
    menus: ["\n\nMENU"],
  }),
  false,
);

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
  throw new Error(`${report.failed} misc sweep case(s) differ. See ${join(outDir, "report.json")}`);
}
