import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { channelResultId } from "../src/backend/channel-service";

const outDir = join(import.meta.dir, "..", ".openbot-build", "channel-result-id-native-e2e");
mkdirSync(outDir, { recursive: true });

const cases: ReadonlyArray<{ name: string; actual: unknown; expected: unknown }> = [
  { name: "zero", actual: channelResultId({ id: "task-1", taskRevision: 0 }), expected: "channel-result-task-1-revision-0" },
  { name: "one", actual: channelResultId({ id: "task-1", taskRevision: 1 }), expected: "channel-result-task-1-revision-1" },
  { name: "accent", actual: channelResultId({ id: "é", taskRevision: 2 }), expected: "channel-result-é-revision-2" },
  {
    name: "large",
    actual: channelResultId({ id: "assign-42", taskRevision: Number.MAX_SAFE_INTEGER }),
    expected: "channel-result-assign-42-revision-9007199254740991",
  },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));
const failed = results.filter(({ pass }) => !pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed })}\n`);
if (failed > 0) throw new Error(`${failed} channel result id case(s) differ. See ${join(outDir, "report.json")}`);
