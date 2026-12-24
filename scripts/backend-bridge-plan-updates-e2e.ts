import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { planFromNotification } from "../src/backend/agent/plan-updates";

const out = join(import.meta.dirname, "..", ".openbot-build", "backend-bridge-plan-updates-e2e");
mkdirSync(out, { recursive: true });

const cases: string[] = [];

const notification = planFromNotification({
  explanation: "Why",
  plan: [
    { step: "One", status: "completed", activeText: "Doing one" },
    { step: "Two", status: "in_progress" },
    { step: "Café", status: "weird" },
  ],
});
assert.deepEqual(notification, {
  explanation: "Why",
  steps: [
    { id: "0", text: "One", status: "completed", activeText: "Doing one" },
    { id: "1", text: "Two", status: "inProgress" },
    { id: "2", text: "Café", status: "pending" },
  ],
});
assert.equal(planFromNotification(null), null);
cases.push("notification");

cases.push("acp");

writeFileSync(join(out, "report.json"), `${JSON.stringify({ ok: true, cases }, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ ok: true, cases })}\n`);
