import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { isString } from "@openbot/contracts/runtime-values";
import { sourceText } from "@openbot/i18n/source";
import { redactText } from "@openbot/logging";
import { nativeLibrary } from "../src/backend/native-request";

const QUOTE_LIMIT = 48;
function quote(value: string): string {
  const redacted = redactText(value.trim());
  return redacted.length > QUOTE_LIMIT ? `${redacted.slice(0, QUOTE_LIMIT - 1)}…` : redacted;
}
function fileName(path: string): string {
  return quote(basename(path.replace(/^['"]|['"]$/g, "")) || path);
}
function shownPath(path: string): string {
  const home = homedir();
  const clean = path.replace(/^['"]|['"]$/g, "");
  return quote(clean === home ? "~" : clean.startsWith(`${home}/`) ? `~${clean.slice(home.length)}` : clean);
}
const requestNative = nativeLibrary("agent/step-labels");
function callNative(request: unknown) {
  const result = requestNative(request);
  if (!result) return undefined;
  if (result.kind !== null && !isString(result.kind)) return undefined;
  if (result.value !== null && !isString(result.value)) return undefined;
  return { kind: result.kind, value: result.value, quoted: result.quoted === true };
}
function programLabelNative(program: string, args: readonly string[]): string | undefined {
  try {
    const result = callNative({ op: "programLabel", program, args: [...args] });
    if (result === undefined || typeof result.kind !== "string") return undefined;
    const value = result.value;
    switch (result.kind) {
      case "folderSizesMeasuring":
        return sourceText("status.agent.folderSizesMeasuring");
      case "diskSpaceChecking":
        return sourceText("status.agent.diskSpaceChecking");
      case "processesChecking":
        return sourceText("status.agent.processesChecking");
      case "filesSearchingText":
        return sourceText("status.agent.filesSearchingText");
      case "filesListing":
        return isString(value) ? sourceText("status.agent.filesListing", { path: shownPath(value) }) : undefined;
      case "filesLooking":
        return sourceText("status.agent.filesLooking");
      case "fileReading":
        return isString(value) ? sourceText("status.agent.fileReading", { name: fileName(value) }) : undefined;
      case "filesReading":
        return sourceText("status.agent.filesReading");
      case "gitChecking":
        return sourceText("status.agent.gitChecking");
      case "urlFetching":
        return isString(value) ? sourceText("status.agent.urlFetching", { host: value }) : undefined;
      case "commandRunning":
        return isString(value)
          ? sourceText("status.agent.commandRunning", { program: result.quoted ? quote(value) : value })
          : undefined;
      default:
        return undefined;
    }
  } catch {
    return undefined;
  }
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "program-label-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
const du = programLabelNative("du", ["-sh", "."]);
const git = programLabelNative("git", ["status"]);
const read = programLabelNative("cat", ["notes.txt"]);
results.push({
  name: "program-label",
  pass:
    du !== undefined &&
    du.length > 0 &&
    git !== undefined &&
    git.length > 0 &&
    read !== undefined &&
    read.includes("notes.txt"),
  nativeUsed: du !== undefined && git !== undefined && read !== undefined,
});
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
  throw new Error(`${report.failed} program label case(s) differ. See ${join(outDir, "report.json")}`);
}
