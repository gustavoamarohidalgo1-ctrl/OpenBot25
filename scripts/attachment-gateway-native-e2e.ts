import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";
const { answer } = nativeAdapter("attachment-files");
const withoutTurnCopiesPlanNative = (input: object) => answer("withoutTurnCopiesPlan", input);
const openSourceFailureNative = (input: object) => answer("openSourceFailure", input);
const sharedReferencePathNative = (value: string) => answer("sharedReferencePath", { value });
const answerFileAcceptedNative = (input: object) => answer("answerFileAccepted", input);

const outDir = join(import.meta.dir, "..", ".openbot-build", "attachment-gateway-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];

function record(name: string, nativeUsed: boolean, actual: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(actual) === JSON.stringify(expected),
    nativeUsed,
  });
}

const plan = withoutTurnCopiesPlanNative({
  staged: [
    { id: "a", digest: "d1" },
    { id: "b", digest: null },
    { id: "c", digest: "d2" },
    { id: "d", digest: "d1" },
  ],
  shown: [{ digest: "d2" }, { digest: "d1" }, { digest: "d2" }],
});
record("without-turn-copies", plan !== undefined, plan, {
  keep: [1],
  shown: [1, 0, 1],
  copies: ["a", "c", "d"],
});
const emptyPlan = withoutTurnCopiesPlanNative({ staged: [], shown: [] });
record("without-turn-copies-empty", emptyPlan !== undefined, emptyPlan, {
  keep: [],
  shown: [],
  copies: [],
});

const workspaceFailure = openSourceFailureNative({
  allowAnyReadablePath: false,
  reasons: ["the path is a symbolic link", "the file is outside these folders", "the path is a symbolic link"],
  path: "/tmp/file",
});
record(
  "open-source-failure-workspace",
  workspaceFailure !== undefined,
  workspaceFailure,
  "Attachment files must exist inside this agent's workspace or the OpenBot shared directory. Reason: the path is a symbolic link; the file is outside these folders.",
);
const uploadFailure = openSourceFailureNative({
  allowAnyReadablePath: true,
  reasons: ["bad"],
  path: "C:Users\\name\\file",
});
record(
  "open-source-failure-upload-backslashes",
  uploadFailure !== undefined,
  uploadFailure,
  "Upload files must exist, be regular files, and be readable by OpenBot. Reason: the path lost its backslashes; write it with forward slashes, such as C:/Users/…; bad.",
);
const duplicateReason = openSourceFailureNative({
  allowAnyReadablePath: true,
  reasons: ["the path lost its backslashes; write it with forward slashes, such as C:/Users/…"],
  path: "C:Users\\name",
});
record(
  "open-source-failure-dedupe",
  duplicateReason !== undefined,
  duplicateReason,
  "Upload files must exist, be regular files, and be readable by OpenBot. Reason: the path lost its backslashes; write it with forward slashes, such as C:/Users/….",
);

for (const [name, value, expected] of [
  ["shared-home", "~/OpenBot/Shared/a", true],
  ["shared-openbot", "OpenBot/Shared/a", true],
  ["shared-relative", "Shared/a", true],
  ["shared-windows-normalized", "\\Shared\\a", false],
  ["shared-drive", "C:\\Shared\\a", false],
  ["shared-unrelated", "x/Shared/a", false],
] as const) {
  const actual = sharedReferencePathNative(value);
  record(`shared-reference-${name}`, actual !== undefined, actual, expected);
}

for (const [name, input, expected] of [
  ["answer-metadata-failed", { metadataSuccess: false, size: null, path: "/a", keptPaths: [] }, false],
  ["answer-limit-exact", { metadataSuccess: true, size: 26_214_400, path: "/a", keptPaths: [] }, true],
  ["answer-limit-over", { metadataSuccess: true, size: 26_214_401, path: "/a", keptPaths: [] }, false],
  ["answer-duplicate-path", { metadataSuccess: true, size: 10, path: "/a", keptPaths: ["/a"] }, false],
  ["answer-other-kept", { metadataSuccess: true, size: 0, path: "/a", keptPaths: ["/b"] }, true],
  ["answer-missing-size", { metadataSuccess: true, size: null, path: "/a", keptPaths: [] }, false],
] as const) {
  const actual = answerFileAcceptedNative(input);
  record(`answer-file-${name}`, actual !== undefined, actual, expected);
}

const failed = results.filter((item) => !item.pass);
const report = {
  ok: failed.length === 0,
  cases: results.length,
  nativeUsed: results.filter((item) => item.nativeUsed).length,
  failed,
};
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
if (failed.length > 0) process.exit(1);
