import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { bridgeValue } from "../src/backend/rust-backend";

const agents = ["a1", "a2", "a3"].map((id) => ({ id, name: id.toUpperCase() }));
const members = (...ids: string[]) => ids.map((agentId) => ({ agentId }));
const channel = {
  id: "c1",
  name: "Team",
  title: "Work",
  instructions: "Be short.",
  icon: "star",
  members: members("a1", "a2"),
  leadAgentId: "a2",
};
const base = {
  name: "Team",
  title: "Work",
  instructions: "Be short.",
  members: members("a1", "a2"),
  leadAgentId: "a2",
};

const update = (changes: DynamicRecord) =>
  bridgeValue({ op: "agentToolsLogic.channelUpdateDraft", c: channel, a: { channelId: "c1", ...changes }, g: agents });

const cases = [
  {
    name: "members-basic",
    run: () => update({ removeMemberAgentIds: ["a1"], addMemberAgentIds: ["a3"] }),
    expected: { draft: { ...base, members: members("a2", "a3") } },
  },
  {
    name: "lead-removed",
    run: () => update({ removeMemberAgentIds: ["a2"] }),
    expected: { draft: { ...base, members: members("a1"), leadAgentId: null } },
  },
  { name: "lead-kept", run: () => update({ name: "New" }), expected: { draft: { ...base, name: "New" } } },
  { name: "lead-set", run: () => update({ leadAgentId: "a1" }), expected: { draft: { ...base, leadAgentId: "a1" } } },
  {
    name: "lead-cleared",
    run: () => update({ leadAgentId: null }),
    expected: { draft: { ...base, leadAgentId: null } },
  },
  { name: "icon-set", run: () => update({ icon: "moon" }), expected: { draft: { ...base, icon: "moon" } } },
  { name: "icon-cleared", run: () => update({ icon: null }), expected: { draft: { ...base, icon: null } } },
];

assert.ok(cases.length > 0, "This script has no cases.");
const results = [];
for (const { name, run, expected } of cases) {
  const actual = run();
  const pass = isDeepStrictEqual(actual, expected);
  results.push(pass ? { name, pass } : { name, pass, actual, expected });
}
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
const directory = join(import.meta.dirname, "..", ".openbot-build", "channel-draft-native-e2e");
mkdirSync(directory, { recursive: true });
writeFileSync(join(directory, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
assert.equal(failed, 0, `${failed} channel-draft-native-e2e case(s) differ. See ${join(directory, "report.json")}`);
