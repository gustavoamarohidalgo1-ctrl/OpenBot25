import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const grokClientOps = nativeInlineAdapter("grok-client", "openbot_native_grok_client_v1").required;
const channelAgentToolsOps = nativeAdapter("agent/channel-agent-tools").api;
const imageGenerationOps = nativeInlineAdapter("agent/image-generation", "openbot_native_image_generation_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-twentyseven-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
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
  "updated-draft",
  channelAgentToolsOps.updatedChannelDraftNative({
    storedMembers: ["a1", "a2"],
    removed: ["a2"],
    added: ["a3"],
    availableFlags: [true],
    unknownMessages: [null],
    leadHasExplicit: false,
    leadExplicit: null,
    storedLead: "a1",
    memberLimit: 10,
    storedName: "Old",
    storedTitle: "OT",
    storedInstructions: "OI",
    argName: "New",
    argTitle: null,
    argInstructions: null,
    isolated: null,
    iconPresent: true,
    iconValue: "star",
  }),
  {
    name: "New",
    title: "OT",
    instructions: "OI",
    members: [{ agentId: "a1" }, { agentId: "a3" }],
    leadAgentId: "a1",
    icon: "star",
  },
);
push(
  results,
  "updated-draft-lead-removed",
  channelAgentToolsOps.updatedChannelDraftNative({
    storedMembers: ["a1"],
    removed: ["a1"],
    added: [],
    availableFlags: [],
    unknownMessages: [],
    leadHasExplicit: false,
    leadExplicit: null,
    storedLead: "a1",
    memberLimit: 10,
    storedName: "N",
    storedTitle: "T",
    storedInstructions: "I",
    argName: null,
    argTitle: null,
    argInstructions: null,
    isolated: false,
    iconPresent: false,
    iconValue: "",
  }),
  { name: "N", title: "T", instructions: "I", members: [], leadAgentId: null, isolated: false },
);

push(
  results,
  "mark-incomplete-interrupt",
  imageGenerationOps.markIncompleteMediaGenerationNative({
    hasMedia: true,
    status: "interrupted",
    hasAttachments: false,
    errorNullish: true,
  }),
  "interrupt",
);
push(
  results,
  "mark-incomplete-fail",
  imageGenerationOps.markIncompleteMediaGenerationNative({
    hasMedia: true,
    status: "completed",
    hasAttachments: false,
    errorNullish: false,
  }),
  "fail",
);
push(
  results,
  "mark-incomplete-none",
  imageGenerationOps.markIncompleteMediaGenerationNative({
    hasMedia: true,
    status: "completed",
    hasAttachments: true,
    errorNullish: true,
  }),
  "none",
);
push(
  results,
  "grok-discovery-files",
  grokClientOps.grokDiscoverySessionFilesNative({
    valid: true,
    grokHome: "/home/u/.grok",
    encodedCwd: "%2Fwork",
    sessionId: "sess9",
    separator: "/",
  }),
  ["/home/u/.grok/sessions/%2Fwork/sess9"],
);
push(
  results,
  "grok-discovery-files-invalid",
  grokClientOps.grokDiscoverySessionFilesNative({
    valid: false,
    grokHome: "/home/u/.grok",
    encodedCwd: "%2Fwork",
    sessionId: "bad id",
    separator: "/",
  }),
  [],
);

push(
  results,
  "windows-launcher-target",
  bridgeValue({
    op: "cliFlow.windowsLauncherScriptTarget",
    platform: "win32",
    comspec: "",
    script: "C:\\tools\\run%20.cmd",
    args: ["a", "b c"],
  }),
  { command: "cmd.exe", args: ["/d", "/s", "/c", '""C:\\tools\\run%%20.cmd" a b c"'], windowsVerbatimArguments: true },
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
  throw new Error(`${report.failed} misc sweep twentyseven case(s) differ. See ${join(outDir, "report.json")}`);
}
