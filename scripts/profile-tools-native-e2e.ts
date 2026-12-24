import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { CHANNEL_ICON_NAMES } from "@openbot/contracts/ipc";
import {
  channelAgentToolErrorMessage,
  createChannelToolSchema,
  updateChannelToolSchema,
} from "../src/backend/agent/channel-agent-tools";

import {
  createAgentToolSchema,
  profileAgentToolErrorMessage,
  profileToolErrorMessage,
  restrictionInput,
  widensAgentSettings,
} from "../src/backend/agent/profile-tools";

import type { ProfileIssueNative, RestrictionInputNative } from "../src/backend/agent/profile-tools-native-types";

function widensSettingsNative(access: string | null | undefined, computerUse: boolean | null | undefined, enforced: boolean, computerEnabled: boolean): boolean | undefined {
    return callNative.select("boolean", { op: "widensSettings", access, computerUse, enforced, computerEnabled }, "widens");
}
function restrictionInputNative(access: string | null | undefined, computerUse: boolean | null | undefined): RestrictionInputNative | undefined {
    const result = callNative.decode("restrictionInputNative", { op: "restrictionInput", access, computerUse });
    if (!result)
        return undefined;
    return {
        ...(result.access === null ? {} : { access: result.access }),
        ...(result.computerUse === null ? {} : { computerUse: result.computerUse }),
    };
}
function profileErrorMessageNative(issues: readonly ProfileIssueNative[]): string | undefined {
    return callNative.select("text", { op: "errorMessageFromIssues", issues }, "text");
}
function channelUnsupportedTextNative(tool: string, path: readonly PropertyKey[], createFields: readonly string[], updateFields: readonly string[], iconFields: readonly string[]): string | undefined {
    return callNative.select("text", { op: "channelUnsupportedText", tool, path, createFields, updateFields, iconFields }, "text");
}
import type { NativeRecord } from "../src/backend/native-protocol-types";import { nativeLibrary } from "../src/backend/native-request";

const callNative = nativeLibrary("agent/profile-tools");
function profileUnsupportedTextNative(fields: NativeRecord<"ProfileUnsupportedTextInput">): string | undefined {
  return callNative.select(
    "text",
    {
      op: "profileUnsupportedText",
      tool: fields.tool,
      path: [...fields.path],
      toolFields: fields.toolFields,
      backupModelsFields: fields.backupModelsFields,
      backupModelFields: fields.backupModelFields,
    },
    "text",
  );
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "profile-tools-native-e2e");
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

record("widens:full-enforced", widensSettingsNative("full", undefined, true, false) === true, true);
record("widens:full-not-enforced", widensSettingsNative("full", undefined, false, false) === false, true);
record("widens:workspace-no", widensSettingsNative("workspace", undefined, true, false) === false, true);
record("widens:computer-not-enabled", widensSettingsNative(null, true, false, false) === true, true);
record("widens:computer-enabled", widensSettingsNative(null, true, false, true) === false, true);
record("widens:computer-false", widensSettingsNative(null, false, true, false) === false, true);
record("widens:full-and-computer", widensSettingsNative("full", true, false, false) === true, true);
record("widens:none", widensSettingsNative(undefined, undefined, true, true) === false, true);

record(
  "restriction:both",
  JSON.stringify(restrictionInputNative("workspace", false)) === '{"access":"workspace","computerUse":false}',
  true,
);
record(
  "restriction:access-only",
  JSON.stringify(restrictionInputNative("workspace", true)) === '{"access":"workspace"}',
  true,
);
record(
  "restriction:computer-only",
  JSON.stringify(restrictionInputNative("full", false)) === '{"computerUse":false}',
  true,
);
record("restriction:neither", JSON.stringify(restrictionInputNative(undefined, undefined)) === "{}", true);
record(
  "restriction:null-computer",
  JSON.stringify(restrictionInputNative("workspace", null)) === '{"access":"workspace"}',
  true,
);

function issue(over: Partial<ProfileIssueNative>): ProfileIssueNative {
  return { code: "invalid_type", path: ["name"], message: "Expected string", ...over };
}

function messageIs(issues: readonly ProfileIssueNative[], expected: string): boolean {
  return profileErrorMessageNative(issues) === expected;
}

record("error:plain", messageIs([issue({})], "name: Expected string Correct the arguments and retry."), true);
record(
  "error:nested-numeric-path",
  messageIs(
    [issue({ path: ["backupModels", "order", 2], message: "Bad entry" })],
    "backupModels.order.2: Bad entry Correct the arguments and retry.",
  ),
  true,
);
record(
  "error:empty-path",
  messageIs([issue({ path: [], message: "Nope" })], "arguments: Nope Correct the arguments and retry."),
  true,
);
record(
  "error:too-big-string",
  messageIs(
    [
      issue({
        code: "too_big",
        path: ["title"],
        message: "Too big",
        origin: "string",
        maximum: 10,
        input: "123456789012",
      }),
    ],
    "title must have at most 10 characters; received 12. Shorten it and retry. Correct the arguments and retry.",
  ),
  true,
);
record(
  "error:too-big-nonstring-origin",
  messageIs(
    [issue({ code: "too_big", path: ["items"], message: "Too big", origin: "array", maximum: 3, input: [] })],
    "items: Too big Correct the arguments and retry.",
  ),
  true,
);
record(
  "error:too-big-nonstring-input",
  messageIs(
    [issue({ code: "too_big", path: ["title"], message: "Too big", origin: "string", maximum: 10, input: 42 })],
    "title: Too big Correct the arguments and retry.",
  ),
  true,
);
record(
  "error:unrecognized-text",
  messageIs(
    [
      issue({
        code: "unrecognized_keys",
        path: ["extra"],
        message: "Unrecognized",
        unsupportedText: "Remove unsupported profile fields. Extra.",
      }),
    ],
    "Remove unsupported profile fields. Extra. Correct the arguments and retry.",
  ),
  true,
);
record(
  "error:unrecognized-default",
  messageIs(
    [issue({ code: "unrecognized_keys", path: ["extra"], message: "Unrecognized" })],
    "Remove unsupported profile fields. Correct the arguments and retry.",
  ),
  true,
);
record(
  "error:multiple",
  messageIs(
    [issue({ message: "A" }), issue({ path: [], message: "B" })],
    "name: A arguments: B Correct the arguments and retry.",
  ),
  true,
);
record("error:empty-list", messageIs([], " Correct the arguments and retry."), true);

function summary(over: Partial<AgentSummary>): AgentSummary {
  return {
    id: "a1",
    name: "Ada",
    title: "",
    description: "",
    notifications: true,
    provider: "codex",
    model: "test-model",
    reasoningEffort: "medium",
    threadId: null,
    workspacePath: "/tmp/ws",
    preview: "",
    updatedAt: null,
    avatarSeed: "seed-1",
    avatarHue: 0,
    avatarUrl: null,
    ...over,
  };
}

{
  const confined = summary({ access: "workspace", computerUse: false });
  record("wired:widens-full-on-confined", widensAgentSettings(confined, "full", undefined) === true, true);
  record("wired:widens-workspace-on-confined", widensAgentSettings(confined, "workspace", undefined) === false, true);
  record("wired:widens-computer-on-confined", widensAgentSettings(confined, undefined, true) === true, true);
  const open = summary({ access: "full", computerUse: true });
  record("wired:widens-none-on-open", widensAgentSettings(open, "full", true) === false, true);
  record(
    "wired:restriction",
    JSON.stringify(restrictionInput("workspace", false)) === '{"access":"workspace","computerUse":false}',
    true,
  );
  record("wired:restriction-empty", JSON.stringify(restrictionInput("full", true)) === "{}", true);
}

function caughtText(run: () => unknown, format: (error: unknown) => string): string {
  try {
    run();
    return "";
  } catch (error) {
    return format(error);
  }
}

{
  const text = caughtText(
    () => createAgentToolSchema.parse({ name: 123, initialMessage: "hi" }),
    (error) => profileToolErrorMessage(error),
  );
  record("wired:zod-type-error", text.startsWith("name: ") && text.endsWith(" Correct the arguments and retry."), true);
  const longText = caughtText(
    () =>
      createAgentToolSchema.parse({
        name: "x".repeat(INPUT_LIMITS.agentName + 5),
        description: "",
        initialMessage: "hi",
      }),
    (error) => profileToolErrorMessage(error),
  );
  record(
    "wired:zod-too-big",
    longText.startsWith("name: Too big:") && longText.endsWith(" Correct the arguments and retry."),
    true,
  );
  const parseKeyError = () =>
    createAgentToolSchema.parse({ name: "Ok", description: "", initialMessage: "hi", bogus: 1 });
  record(
    "wired:zod-unrecognized-default",
    caughtText(parseKeyError, (error) => profileToolErrorMessage(error)).startsWith(
      "Remove unsupported profile fields.",
    ),
    true,
  );
  record(
    "wired:zod-unrecognized-tool-fields",
    caughtText(parseKeyError, (error) => profileAgentToolErrorMessage("create_agent", error)).includes(
      "create_agent takes only:",
    ),
    true,
  );
  record("wired:error-object", profileToolErrorMessage(new Error("boom")) === "boom", false);
  record("wired:error-string", profileToolErrorMessage("plain") === "plain", false);
}

{
  const createFields = ["name", "title"];
  const updateFields = ["name"];
  const iconFields = ["name", "hue"];
  record(
    "channel:create-root",
    channelUnsupportedTextNative("create_channel", [], createFields, updateFields, iconFields) ===
      "Remove the fields that create_channel does not take. It takes: name, title.",
    true,
  );
  record(
    "channel:update-root",
    channelUnsupportedTextNative("update_channel", [], createFields, updateFields, iconFields) ===
      "Remove the fields that update_channel does not take. It takes: name.",
    true,
  );
  record(
    "channel:other-tool-root",
    channelUnsupportedTextNative("remove_channel", [], createFields, updateFields, iconFields) ===
      "Remove the fields that remove_channel does not take. It takes: name.",
    true,
  );
  record(
    "channel:icon-root",
    channelUnsupportedTextNative("create_channel", ["icon"], createFields, updateFields, iconFields) ===
      "Remove the fields that icon does not take. It takes: name, hue.",
    true,
  );
  record(
    "channel:nested-path",
    channelUnsupportedTextNative("create_channel", ["members", 0, "bogus"], createFields, updateFields, iconFields) ===
      "Remove the fields that members.0.bogus does not take.",
    true,
  );
  record(
    "channel:icon-nested",
    channelUnsupportedTextNative("update_channel", ["icon", "bogus"], createFields, updateFields, iconFields) ===
      "Remove the fields that icon.bogus does not take.",
    true,
  );

  const channelText = (tool: string, run: () => unknown): string =>
    caughtText(run, (error) => channelAgentToolErrorMessage(tool, error));
  const createError = () => createChannelToolSchema.parse({ name: "Team", memberAgentIds: ["a1"], bogus: 1 });
  const updateError = () => updateChannelToolSchema.parse({ channelId: "c1", bogus: 1 });
  const iconError = () =>
    createChannelToolSchema.parse({
      name: "Team",
      memberAgentIds: ["a1"],
      icon: { name: CHANNEL_ICON_NAMES[0], hue: 0, bogus: 1 },
    });
  const CREATE_FIELDS =
    "Remove the fields that create_channel does not take. It takes: name, title, instructions, memberAgentIds, leadAgentId, isolated, icon, imagePath.";
  const UPDATE_FIELDS =
    "Remove the fields that update_channel does not take. It takes: channelId, name, title, instructions, addMemberAgentIds, removeMemberAgentIds, leadAgentId, isolated, icon, imagePath, archived.";
  const ICON_FIELDS = "Remove the fields that icon does not take. It takes: name, hue.";
  for (const [name, tool, run, expected] of [
    ["channel-wired:create-root", "create_channel", createError, CREATE_FIELDS],
    ["channel-wired:update-root", "update_channel", updateError, UPDATE_FIELDS],
    ["channel-wired:icon-root", "create_channel", iconError, ICON_FIELDS],
  ] as const) {
    record(name, channelText(tool, run) === `${expected} Correct the arguments and retry.`, true);
  }
}

record(
  "nonascii:native-error",
  profileErrorMessageNative([issue({ message: "café" })]) === "name: café Correct the arguments and retry.",
  true,
);
record("nonascii:wired-error-object", profileToolErrorMessage(new Error("café")) === "café", true);

results.push({
  name: "profile-unsupported-text",
  pass:
    profileUnsupportedTextNative({
      tool: "create_agent",
      path: [],
      toolFields: ["name", "provider"],
      backupModelsFields: "order",
      backupModelFields: "id",
    }) === "Remove unsupported profile fields. create_agent takes only: name, provider." &&
    profileUnsupportedTextNative({
      tool: "update_profile",
      path: ["backupModels"],
      toolFields: null,
      backupModelsFields: "order, keep",
      backupModelFields: "id, provider",
    }) ===
      "Remove unsupported profile fields. backupModels takes only: order, keep. Each backupModels.order entry takes only: id, provider." &&
    profileUnsupportedTextNative({
      tool: "update_profile",
      path: ["backupModels", "order", 2],
      toolFields: null,
      backupModelsFields: "order",
      backupModelFields: "id",
    }) === "Remove unsupported profile fields. Each backupModels.order entry takes only: id." &&
    profileUnsupportedTextNative({
      tool: "create_agent",
      path: ["bogus"],
      toolFields: null,
      backupModelsFields: "order",
      backupModelFields: "id",
    }) === "Remove unsupported profile fields.",
  nativeUsed: true,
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
  throw new Error(`${report.failed} profile tools case(s) differ. See ${join(outDir, "report.json")}`);
}
