import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeLibrary } from "../src/backend/native-request";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "conversation-prune-native-e2e");
mkdirSync(outDir, { recursive: true });

const superseded = `
    aggregate_type = 'thread' AND aggregate_id = ? AND sequence < ?
      AND (json_type(payload_json, '$.snapshot') = 'object'
        OR json_type(payload_json, '$.streamedMessage') = 'object')`;
const { value: statements } = nativeLibrary("database/conversation-prune").request<{
  value: { deleteActivitiesSql: string; deleteEventsSql: string };
}>("conversationPruneAll");

const cases = [
  {
    name: "prune-activities",
    check: () =>
      assert.equal(
        statements.deleteActivitiesSql,
        `DELETE FROM projection_thread_activities
     WHERE thread_id = ? AND last_event_sequence IN (
       SELECT sequence FROM orchestration_events WHERE ${superseded}
     )`,
      ),
  },
  {
    name: "prune-events",
    check: () =>
      assert.equal(statements.deleteEventsSql, `DELETE FROM orchestration_events WHERE ${superseded} RETURNING command_id`),
  },
];

const results = cases.map(({ name, check }) => {
  try {
    check();
    return { name, pass: true };
  } catch (error) {
    return { name, pass: false, detail: error instanceof Error ? error.message : String(error) };
  }
});
const failed = results.filter((entry) => !entry.pass);
writeFileSync(
  join(outDir, "report.json"),
  `${JSON.stringify({ total: results.length, failed: failed.length, results }, null, 2)}\n`,
);
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
for (const { name, detail } of failed) process.stderr.write(`${name}: ${detail}\n`);
process.exit(failed.length > 0 ? 1 : 0);
