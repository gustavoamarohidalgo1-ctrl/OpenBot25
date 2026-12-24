import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type DynamicRecord, isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeAdapter } from "../src/backend/native-request";

const routineToolsOps = nativeAdapter("agent/routine-tools").api;
const outDir = join(import.meta.dir, "..", ".openbot-build", "channel-routine-tool-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
function baseFields(extra: DynamicRecord) {
  return {
    tool: "channel_list_routines",
    argsError: null,
    args: {},
    activePresent: false,
    activeBool: null,
    nameResult: null,
    instructionResult: null,
    timezoneResult: null,
    scheduleResult: null,
    policiesResult: null,
    routineIdResult: null,
    current: null,
    allRoutines: [],
    ...extra,
  };
}
const results: CaseResult[] = [];
function check(name: string, pass: boolean, native: unknown): void {
  results.push({ name, pass, nativeUsed: native !== undefined });
}
const list = parseNative(routineToolsOps.channelRoutineToolNative(baseFields({})));
check("list", isDynamicRecord(list) && list.action === "list", list);
const created = parseNative(
  routineToolsOps.channelRoutineToolNative(
    baseFields({
      tool: "channel_create_routine",
      args: { name: "Daily", instruction: "Do it" },
      nameResult: { value: "Daily" },
      instructionResult: { value: "Do it" },
      timezoneResult: { value: "UTC" },
      scheduleResult: { value: { kind: "daily" } },
      policiesResult: { value: {} },
    }),
  ),
);
check(
  "create",
  isDynamicRecord(created) && created.action === "create" && created.name === "Daily" && created.active === true,
  created,
);
const duplicate = parseNative(
  routineToolsOps.channelRoutineToolNative(
    baseFields({
      tool: "channel_create_routine",
      args: { name: "daily" },
      nameResult: { value: "daily" },
      instructionResult: { value: "Do it" },
      timezoneResult: { value: "UTC" },
      scheduleResult: { value: { kind: "daily" } },
      policiesResult: { value: {} },
      allRoutines: [{ id: "r1", name: "Daily" }],
    }),
  ),
);
check(
  "create-duplicate",
  isDynamicRecord(duplicate) && typeof duplicate.error === "string" && duplicate.error.includes("already exists"),
  duplicate,
);
const deleted = parseNative(
  routineToolsOps.channelRoutineToolNative(
    baseFields({
      tool: "channel_delete_routine",
      args: { routineId: "r1" },
      routineIdResult: { value: "r1" },
      current: { id: "r1", name: "Daily" },
    }),
  ),
);
check("delete", isDynamicRecord(deleted) && deleted.action === "delete" && deleted.routineName === "Daily", deleted);
const unknown = parseNative(
  routineToolsOps.channelRoutineToolNative(
    baseFields({
      tool: "channel_frobnicate",
      args: { routineId: "r1" },
      routineIdResult: { value: "r1" },
      current: { id: "r1", name: "Daily" },
    }),
  ),
);
check(
  "unknown-tool",
  isDynamicRecord(unknown) && unknown.error === "Unknown channel tool." && unknown.errorKind === "plain",
  unknown,
);
const emptyUpdate = parseNative(
  routineToolsOps.channelRoutineToolNative(
    baseFields({
      tool: "channel_update_routine",
      args: { routineId: "r1" },
      routineIdResult: { value: "r1" },
      current: { id: "r1", name: "Daily" },
      policiesResult: { value: {} },
    }),
  ),
);
check(
  "update-empty",
  isDynamicRecord(emptyUpdate) && emptyUpdate.error === "At least one routine update is required.",
  emptyUpdate,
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
  throw new Error(`${report.failed} channel routine tool case(s) differ. See ${join(outDir, "report.json")}`);
}
