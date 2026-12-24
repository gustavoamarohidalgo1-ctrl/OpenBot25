import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import {
  routineListInstruction,
  routineOperations,
  routineToolArguments,
  routineToolPolicies,
  routineToolSchedule,
  routineToolString,
} from "../src/backend/agent/routine-tools";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "routine-tools-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean): void {
  results.push({ name, pass });
}

type Outcome = { ok: true; value: unknown } | { ok: false; error: string };

function outcome(run: () => unknown): Outcome {
  try {
    return { ok: true, value: run() };
  } catch (error) {
    return { ok: false, error: error instanceof Error ? `${error.name}:${error.message}` : "unknown" };
  }
}

function sameOutcome(left: Outcome, right: Outcome): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

const EXPECTED: Readonly<Record<string, Outcome>> = {
  "string:valid-untrimmed": {"ok": true, "value": "  padded  "},
  "string:blank": {"ok": false, "error": "Error:required."},
  "string:nonstring": {"ok": false, "error": "Error:required."},
  "string:too-long": {"ok": false, "error": "Error:name is too long."},
  "string:at-limit": {"ok": true, "value": "12345"},
  "string:nonascii-fallback": {"ok": true, "value": "café"},
  "policies:both": {"ok": true, "value": {"limitPolicy": "wait", "missedPolicy": "run-once"}},
  "policies:one": {"ok": true, "value": {"missedPolicy": "skip"}},
  "policies:bad-limit": {"ok": false, "error": "Error:limitPolicy must be one of: wait, skip."},
  "policies:bad-missed": {"ok": false, "error": "Error:missedPolicy must be one of: skip, run-once."},
  "policies:nonstring": {"ok": false, "error": "Error:limitPolicy must be one of: wait, skip."},
  "schedule:interval-too-small": {"ok": false, "error": "Error:Routine intervals must be at least 3 minutes. Use 3 minutes or more, or a daily, weekly, or cron schedule."},
  "schedule:interval-at-minimum": {"ok": true, "value": {"kind": "interval", "amount": 3, "unit": "minutes", "anchorAt": "2026-12-01T00:00:00Z"}},
  "schedule:interval-hours": {"ok": true, "value": {"kind": "interval", "amount": 1, "unit": "hours", "anchorAt": "2026-12-01T00:00:00Z"}},
  "schedule:advanced-too-small": {"ok": false, "error": "Error:Routine intervals must be at least 3 minutes. Use 3 minutes or more, or a fixed time."},
  "schedule:advanced-at-time": {"ok": true, "value": {"kind": "advanced", "months": [1, 2], "days": {"kind": "days-of-week", "days": [1, 3]}, "time": {"kind": "at-time", "time": "09:30"}}},
  "schedule:daily-ok": {"ok": true, "value": {"kind": "daily", "time": "08:00"}},
  "schedule:invalid-fallback": {"ok": false, "error": "Error:The routine schedule is invalid."},
};

function check(name: string, run: () => unknown): void {
  const expected = EXPECTED[name];
  if (expected === undefined) throw new Error(`No expected result for ${name}.`);
  record(name, sameOutcome(outcome(run), expected));
}

const missingArguments = { kind: "notRecord" };
for (const { name, value, allowed, expected } of [
  { name: "valid", value: { name: "x", extra: 1 }, allowed: ["name", "extra"], expected: { kind: "ok" } },
  {
    name: "unexpected",
    value: { name: "x", nope: 1 },
    allowed: ["name"],
    expected: { kind: "unexpected", key: "nope" },
  },
  { name: "not-record", value: "junk", allowed: [], expected: missingArguments },
  { name: "array", value: [1], allowed: [], expected: missingArguments },
  { name: "null", value: null, allowed: [], expected: missingArguments },
]) {
  const keys = isDynamicRecord(value) ? Object.keys(value) : [];
  const native = routineOperations.toolArguments(isDynamicRecord(value), keys, allowed);
  const expectedResult: Outcome =
    expected.kind === "ok"
      ? { ok: true, value }
      : {
          ok: false,
          error:
            expected.kind === "unexpected"
              ? "Error:Unexpected routine argument: nope."
              : "Error:Routine tool arguments are required.",
        };
  const run = () => routineToolArguments(value, allowed);
  record(
    `args:${name}`,
    sameOutcome(outcome(run), expectedResult) &&
      JSON.stringify(native) === JSON.stringify(expected),
  );
}

check(
  "string:valid-untrimmed",
  () => routineToolString("  padded  ", "name", 20, "required."),
);
check(
  "string:blank",
  () => routineToolString("   ", "name", 20, "required."),
);
check(
  "string:nonstring",
  () => routineToolString(42, "name", 20, "required."),
);
check(
  "string:too-long",
  () => routineToolString("123456", "name", 5, "required."),
);
check(
  "string:at-limit",
  () => routineToolString("12345", "name", 5, "required."),
);
check(
  "string:nonascii-fallback",
  () => routineToolString("café", "name", 20, "required."),
);

check(
  "policies:both",
  () => routineToolPolicies({ limitPolicy: "wait", missedPolicy: "run-once" }),
);
check(
  "policies:one",
  () => routineToolPolicies({ missedPolicy: "skip" }),
);
check(
  "policies:bad-limit",
  () => routineToolPolicies({ limitPolicy: "nope" }),
);
check(
  "policies:bad-missed",
  () => routineToolPolicies({ missedPolicy: "later" }),
);
check(
  "policies:nonstring",
  () => routineToolPolicies({ limitPolicy: 5 }),
);

const anchor = "2026-12-01T00:00:00Z";
check(
  "schedule:interval-too-small",
  () => routineToolSchedule({ kind: "interval", amount: 2, unit: "minutes", anchorAt: anchor }),
);
check(
  "schedule:interval-at-minimum",
  () => routineToolSchedule({ kind: "interval", amount: 3, unit: "minutes", anchorAt: anchor }),
);
check(
  "schedule:interval-hours",
  () => routineToolSchedule({ kind: "interval", amount: 1, unit: "hours", anchorAt: anchor }),
);
check(
  "schedule:advanced-too-small",
  () =>
    routineToolSchedule({
      kind: "advanced",
      months: [1],
      days: { kind: "every-day" },
      time: { kind: "every", amount: 2, unit: "minutes" },
    }),
);
check(
  "schedule:advanced-at-time",
  () =>
    routineToolSchedule({
      kind: "advanced",
      months: [1, 2],
      days: { kind: "days-of-week", days: [1, 3] },
      time: { kind: "at-time", time: "09:30" },
    }),
);
check(
  "schedule:daily-ok",
  () => routineToolSchedule({ kind: "daily", time: "08:00" }),
);
check(
  "schedule:invalid-fallback",
  () => routineToolSchedule({ kind: "interval", amount: 0, unit: "minutes", anchorAt: anchor }),
);

for (const { name, text } of [
  { name: "short", text: "short text" },
  { name: "exactly-1000", text: "x".repeat(1000) },
  { name: "truncated", text: "x".repeat(1001) },
  { name: "long", text: "y".repeat(2500) },
  { name: "nonascii-fallback", text: `café ${"z".repeat(100)}` },
]) {
  const instruction = text.slice(0, 1000);
  const expected =
    text.length > 1000 ? { instruction, instructionTruncated: true, instructionLength: text.length } : { instruction };
  const expectedNative =
    text.length > 1000
      ? { instruction, truncated: true, instructionLength: text.length }
      : { instruction, truncated: false };
  const native = routineOperations.listInstruction(text, 1000);
  record(
    `list-instruction:${name}`,
    JSON.stringify(routineListInstruction(text)) === JSON.stringify(expected) &&
      JSON.stringify(native) === JSON.stringify(expectedNative),
  );
}

record(
  "read-result-note",
  routineOperations.readResultNoteNative(true, 500) ===
    "This answer stops at the first 500 rows. Count with SELECT count(*), or narrow the query with WHERE, LIMIT, and OFFSET." &&
    routineOperations.readResultNoteNative(false, 500) === null,
);

record(
  "commit-co-author-results",
  JSON.stringify(
    routineOperations.commitCoAuthorResultNative({
      stage: "unchanged",
      enabled: true,
      settingPlace: "PLACE",
      trailer: "T",
    }),
  ) === '{"status":"unchanged","enabled":true}' &&
    routineOperations.commitCoAuthorResultNative({
      stage: "cancelled",
      enabled: true,
      settingPlace: "PLACE",
      trailer: "T",
    })?.next === "Nobody answered the card, so the setting did not change." &&
    routineOperations.commitCoAuthorResultNative({
      stage: "changed",
      enabled: false,
      settingPlace: "PLACE",
      trailer: "Co-authored-by: X",
    })?.next ===
      'Agents no longer add the trailer. Do not add it in this turn either: "Co-authored-by: X". The commits made before keep it; change them only when the user asks. The user can change it in PLACE.',
);

results.push({
  name: "interval-and-problem-detail",
  pass:
    routineOperations.intervalMinutesNative(2, "hours") === 120 &&
    routineOperations.intervalMinutesNative(3, "days") === 4320 &&
    routineOperations.intervalMinutesNative(5, "minutes") === 5 &&
    routineOperations.scheduleProblemDetailNative(["a", "b"]) === "a; b." &&
    routineOperations.scheduleProblemDetailNative([]) === null &&
    (routineOperations.scheduleProblemDetailNative(["x".repeat(700)])?.length ?? 0) === 600,
});

const scheduler = (op: string, a: unknown[]) =>
  Object(bridgeValue(JSON.parse(JSON.stringify({ op: `schedulerVoiceLogic.${op}`, a }))));
const schedulerState = scheduler("rtc", []);
const schedule = { kind: "daily", time: "08:00" };

function toolPlan(op: "ts" | "tcp" | "tup", input: object): string {
  const reply = scheduler("rtp", [Number(schedulerState), op, input]);
  return JSON.stringify(reply.ok ? { value: reply.v } : { error: reply.e });
}

function createPlan(args: object): string {
  const required = { name: "Daily", instruction: "Report.", schedule };
  return toolPlan("tcp", { a: { ...required, ...args }, g: "agent-1", s: "agent-1", z: "UTC", x: [] });
}

function updatePlan(args: object): string {
  return toolPlan("tup", { a: { routineId: "routine-1", ...args }, g: "agent-1", s: "agent-1" });
}

function planned(name: string, actual: string, expected: { field: string; value?: unknown } | { error: string }): void {
  const reply = JSON.parse(actual);
  const plan = reply.value?.i ?? {};
  const wanted = JSON.stringify("error" in expected ? expected.error : expected.value);
  const found = JSON.stringify("error" in expected ? reply.error : plan[expected.field]);
  record(name, found === wanted && ("error" in expected || reply.error === undefined));
}

planned("schedule:tool-invalid", createPlan({ schedule: { kind: "daily", time: "9h" } }), {
  error: "The routine schedule is invalid.",
});
planned("schedule:tool-update-invalid", updatePlan({ schedule: null }), { error: "The routine schedule is invalid." });

const scriptRefusal = {
  error: "checkScript must be the file name of a script in the agent's scripts folder, with no folder part.",
};
planned("runplace:absent", createPlan({}), { field: "runIn" });
planned("runplace:valid", createPlan({ runIn: "thread" }), { field: "runIn", value: "thread" });
planned("runplace:bad", createPlan({ runIn: "elsewhere" }), { error: "runIn must be one of: chat, thread." });
planned("created-script:absent", createPlan({}), { field: "checkScript" });
planned("created-script:valid", createPlan({ checkScript: "check.js" }), { field: "checkScript", value: "check.js" });
planned("created-script:folder", createPlan({ checkScript: "folder/check.js" }), scriptRefusal);
planned("created-script:dotdot", createPlan({ checkScript: "a..b.js" }), scriptRefusal);
planned("check-script:null-value", updatePlan({ checkScript: null }), { field: "checkScript", value: null });
planned("check-script:empty-string", updatePlan({ checkScript: "" }), { field: "checkScript", value: null });
planned("check-script:valid", updatePlan({ checkScript: "my-script_2.mjs" }), {
  field: "checkScript",
  value: "my-script_2.mjs",
});
planned("check-script:nonstring", updatePlan({ checkScript: 42 }), scriptRefusal);

const startedFor = (args: object) => JSON.parse(toolPlan("ts", { t: "list_routines", a: args, s: "sender-1" }));
record("agent-id:default-sender", startedFor({}).value?.g === "sender-1");
record("agent-id:explicit", startedFor({ agentId: "agent-9" }).value?.g === "agent-9");
record("agent-id:blank", startedFor({ agentId: " " }).error === "agentId is required.");

const longSpanish = "Envía la canción “año” 😀. ".repeat(140);
const spanishPreview = routineListInstruction(longSpanish);
record(
  "spanish-long-instruction",
  routineToolString(longSpanish, "instruction", longSpanish.length, "required.") === longSpanish &&
    !JSON.stringify(spanishPreview).includes("\ufffd") &&
    JSON.stringify(spanishPreview).includes("Envía la canción “año” 😀."),
);

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} routine tool case(s) differ. See ${join(outDir, "report.json")}`);
}
