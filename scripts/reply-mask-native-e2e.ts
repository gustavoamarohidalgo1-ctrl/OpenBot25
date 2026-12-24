import { nativeAdapter } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ReplyMask } from "../src/backend/agent/reply-mask";
import type { ModelTextMask } from "../src/backend/mcp-redaction";

const callNativeObject = nativeAdapter("agent/reply-mask");
function settledBoundaryNative(raw: string, settled: number): number | undefined { if (!Number.isInteger(settled) || settled < 0 || settled > raw.length)
    return undefined; const result = callNativeObject({ op: "settledBoundary", raw, settled }); if (!result || typeof result.boundary !== "number" || !Number.isInteger(result.boundary))
    return undefined; return result.boundary >= 0 && result.boundary <= raw.length ? result.boundary : undefined; }

const outDir = join(import.meta.dir, "..", ".openbot-build", "reply-mask-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];
const owner = { agentId: "agent-1", threadId: "thread-1", turnId: "turn-1" };

function secretMask(): ModelTextMask {
  return {
    mask: (text: string) => text.split("SECRET").join("[x]"),
    holdBack: 6,
  };
}

function identityMask(): ModelTextMask {
  return { mask: (text: string) => text, holdBack: 0 };
}

function chunksOf(text: string, size: number): string[] {
  const characters = Array.from(text);
  const parts: string[] = [];
  for (let index = 0; index < characters.length; index += size) parts.push(characters.slice(index, index + size).join(""));
  return parts;
}

function pemKey(lines: number): string {
  const body = Array.from(
    { length: lines },
    (_, index) => `MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC${String(index).padStart(4, "0")}`,
  );
  return ["-----BEGIN PRIVATE KEY-----", ...body, "-----END PRIVATE KEY-----"].join("\n");
}

interface StreamRunResult {
  readonly steps: readonly string[];
  readonly shown: string;
  readonly finished: string | null;
}

function runStream(makeMask: () => ModelTextMask, text: string, chunkSize: number): StreamRunResult {
  const replies = new ReplyMask(makeMask);
  let shown = "";
  const steps: string[] = [];
  for (const delta of chunksOf(text, chunkSize)) {
    shown = replies.append(owner, "message-1", shown, delta);
    steps.push(shown);
  }
  return { steps, shown, finished: replies.finish("message-1")?.text ?? null };
}

function record(name: string, values: readonly unknown[]): void {
  const serialized = values.map((value) => JSON.stringify(value));
  results.push({ name, pass: serialized.every((entry) => entry === serialized[0]) });
}

function boundaryOf(raw: string, settled: number): number {
  const distant = raw.length - 1024;
  let limit = distant;
  for (let start = raw.indexOf("-----BEGIN ", settled); start !== -1 && start < distant; ) {
    const endLine = raw.indexOf("-----END ", start);
    const close = endLine === -1 ? -1 : raw.indexOf("-----", endLine + 9);
    if (close === -1 || close + 5 > distant) {
      limit = close === -1 && raw.length - start > 20_000 ? distant : start;
      break;
    }
    start = raw.indexOf("-----BEGIN ", close + 5);
  }
  for (let index = limit; index > settled; index -= 1) if (/\s/u.test(raw.charAt(index - 1))) return index;
  return limit < distant || raw.length - settled <= 8192 ? settled : distant;
}

function compareStream(name: string, makeMask: () => ModelTextMask, text: string, chunkSize: number): void {
  const { steps, finished } = runStream(makeMask, text, chunkSize);
  const { mask } = makeMask();
  const masked = mask(text);
  const hidden = steps.every((shown) => mask(shown) === shown);
  results.push({ name, pass: hidden && finished === masked && steps.every((shown) => masked.startsWith(shown)) });
  record(`${name}-boundary`, [settledBoundaryNative(text, 0), boundaryOf(text, 0)]);
}

compareStream("short-secret", secretMask, "hello SECRET world ", 3);
compareStream("long-settle-filler", secretMask, `${"word ".repeat(300)}SECRET ${"tail ".repeat(400)}`, 7);
compareStream("long-settle-per-char", secretMask, `${"word ".repeat(200)}SECRET ${"tail ".repeat(200)}`, 1);
compareStream("pem-closed", secretMask, `start\n${pemKey(40)}\nend SECRET tail words here `, 9);
compareStream("pem-unclosed-forced", secretMask, `-----BEGIN PRIVATE KEY-----\n${"A".repeat(21000)}`, 1024);
compareStream("no-spaces-long", secretMask, `${"a".repeat(9000)} SECRET ${"b".repeat(100)}`, 512);
compareStream("unicode-raw", secretMask, `${"café ".repeat(400)}SECRET ${"suite ".repeat(200)}`, 5);
compareStream("identity-long", identityMask, `${"word ".repeat(400)}${"tail ".repeat(400)}`, 13);
compareStream("spanish-emoji", secretMask, "José 😀 “canción”\u00a0cafe\u0301 SECRET ñ\ufeff".repeat(90), 40);
compareStream("spanish-pem", secretMask, `señal\u00a0😀\n${pemKey(40)}\nfin SECRET ${"más ".repeat(400)}`, 90);
compareStream("spanish-no-spaces", secretMask, `${"ñ😀".repeat(3100)}SECRET`, 3);

const replies = new ReplyMask(secretMask);
replies.append(owner, "message-1", "", "pensé en SECRET");
replies.append({ ...owner, turnId: "turn-2" }, "message-2", "", "otro turno");
record("finish-turn-two-messages", [
  [replies.finishTurn("turn-1").map((reply) => reply.text), replies.finish("message-1") ?? null],
  [["pensé en [x]"], null],
]);
record("finish-other-turn", [replies.finish("message-2")?.text, "otro turno"]);

const split = new ReplyMask(secretMask);
const splitShown = ["hola 😀 \ud83d", "\ude00 SECRET ", "fin"].reduce(
  (shown, delta) => split.append(owner, "split", shown, delta),
  "",
);
record("emoji-split-between-chunks", [
  ["hola 😀 😀 [x] fin".startsWith(splitShown), split.finish("split")?.text],
  [true, "hola 😀 😀 [x] fin"],
]);

results.push({
  name: "direct-boundary-word-repeat",
  pass: settledBoundaryNative("word ".repeat(300), 0) === 475,
});
results.push({
  name: "direct-boundary-empty",
  pass: settledBoundaryNative("", 0) === 0,
});
results.push({
  name: "direct-boundary-invalid-settled",
  pass: settledBoundaryNative("abc", 10) === undefined,
});
results.push({
  name: "direct-boundary-spanish-units",
  pass: settledBoundaryNative("café😀 ".repeat(300), 0) === 1071,
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} reply-mask case(s) differ. See ${join(outDir, "report.json")}`);
}
