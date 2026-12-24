import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AGENT_INSTRUCTION_FILE_NAMES } from "@openbot/contracts/ipc";
import { instructionsChangeMessage, writesInstructionFile } from "../src/backend/agent/instructions-changes";
import { nativeInlineAdapter } from "../src/backend/native-request";

const native = nativeInlineAdapter("agent/instructions-changes", "openbot_native_instructions_changes_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "instructions-changes-native-e2e");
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

const WS = "/ws";

interface WriteCase {
  readonly name: string;
  readonly line: string;
  readonly expected: boolean;
}

const writeCases: WriteCase[] = [
  { name: "redirect-single", line: "echo hi > AGENTS.md", expected: true },
  { name: "redirect-append", line: "echo hi >> CLAUDE.md", expected: true },
  { name: "redirect-other", line: "echo hi > notes.txt", expected: false },
  { name: "redirect-quoted", line: 'echo hi > "AGENTS.md"', expected: true },
  { name: "redirect-absolute", line: "cat x > /ws/AGENTS.md", expected: true },
  { name: "redirect-dotdot", line: "echo x > sub/../AGENTS.md", expected: true },
  { name: "sed-in-place", line: "sed -i s/a/b/ AGENTS.md", expected: true },
  { name: "sed-no-in-place", line: "sed s/a/b/ AGENTS.md", expected: false },
  { name: "perl-in-place", line: "perl -i -pe s/a/b/ CLAUDE.md", expected: true },
  { name: "tee-pipe", line: "echo hi | tee AGENTS.md", expected: true },
  { name: "set-content", line: "Set-Content AGENTS.md hi", expected: true },
  { name: "mv-to-instruction", line: "mv old.txt AGENTS.md", expected: true },
  { name: "cp-from-instruction", line: "cp AGENTS.md copy.txt", expected: false },
  { name: "chained-commands", line: "echo a > notes.txt && echo b > AGENTS.md", expected: true },
  { name: "unrelated-command", line: "ls -la", expected: false },
  { name: "cat-read", line: "cat AGENTS.md", expected: false },
  { name: "echo-mention", line: "echo AGENTS.md", expected: false },
  { name: "nonascii-fallback", line: "echo café > AGENTS.md", expected: true },
];

for (const entry of writeCases) {
  record(`writes:${entry.name}`, writesInstructionFile(entry.line, WS) === entry.expected, true);
}

interface NameCase {
  readonly name: string;
  readonly path: string;
  readonly expected: boolean;
}

const nameCases: NameCase[] = [
  { name: "agents-path", path: "/ws/AGENTS.md", expected: true },
  { name: "agents-lowercase", path: "agents.md", expected: true },
  { name: "claude-name", path: "CLAUDE.md", expected: true },
  { name: "readme", path: "/ws/README.md", expected: false },
  { name: "trailing-slash", path: "/ws/AGENTS.md/", expected: true },
  { name: "nonascii-fallback", path: "/ws/café.md", expected: false },
];

for (const entry of nameCases) {
  const named = native.namesInstructionFile(entry.path, AGENT_INSTRUCTION_FILE_NAMES);
  record(`names:${entry.name}`, named === entry.expected, true);
}

interface ChangeCase {
  readonly name: string;
  readonly before: string;
  readonly after: string;
  readonly undoable: boolean;
}

const changeCases: ChangeCase[] = [
  { name: "short-change", before: "old", after: "new", undoable: true },
  { name: "exactly-at-limit", before: "x".repeat(32_000), after: "y".repeat(32_000), undoable: true },
  { name: "before-over-limit", before: "x".repeat(32_001), after: "new", undoable: false },
  { name: "nonascii-over-byte-limit", before: "é".repeat(16_001), after: "new", undoable: false },
  { name: "after-over-limit", before: "old", after: "y".repeat(32_001), undoable: false },
];

for (const entry of changeCases) {
  const { createdAt, ...message } = instructionsChangeMessage("turn-1", { before: entry.before, after: entry.after });
  const undoable = "instructionsChange" in message;
  record(`change:${entry.name}`, createdAt !== "" && undoable === entry.undoable, true);
}

record("spanish-redirect", writesInstructionFile(`echo “canción” >\u00a0${WS}/AGENTS.md`, WS) === true, true);

Object.defineProperty(process, "platform", { value: "win32" });
const windowsCases: WriteCase[] = [
  { name: "redirect", line: "echo canción > agents.md", expected: true },
  { name: "relative", line: "Set-Content .\\sub\\..\\AGENTS.md hi", expected: true },
  { name: "absolute", line: 'copy-item x "c:\\WS\\CLAUDE.md"', expected: true },
  { name: "other-drive", line: "echo a > D:\\ws\\AGENTS.md", expected: false },
  { name: "other-file", line: "echo a > notes.md", expected: false },
];
for (const entry of windowsCases) {
  record(`windows:${entry.name}`, writesInstructionFile(entry.line, "C:\\ws") === entry.expected, true);
}
record("windows:network-workspace", writesInstructionFile("echo x > AGENTS.md", "\\\\server\\share\\ws"), true);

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
  throw new Error(`${report.failed} instructions changes case(s) differ. See ${join(outDir, "report.json")}`);
}
