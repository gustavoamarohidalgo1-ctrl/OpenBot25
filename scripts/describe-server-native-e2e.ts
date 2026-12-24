import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "describe-server-native-e2e");
mkdirSync(outDir, { recursive: true });

const config = {
  id: "srv1",
  name: "Pipe",
  transport: "http",
  enabled: true,
  url: "https://example.com/mcp",
  headers: [{ key: "Authorization", value: "x" }],
};
const signIns = [{ mcpServerId: "srv1", signedIn: true, needsSignIn: false }];
const described = bridgeValue({ op: "mcpFlow.describeServer", a: [config, signIns, config.url] });

const cases = [
  {
    name: "describe-server",
    check: () =>
      assert.deepEqual(described, {
        name: "Pipe",
        transport: "http",
        enabled: true,
        url: "https://example.com/mcp",
        headerNames: ["Authorization"],
        signedIn: true,
      }),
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
