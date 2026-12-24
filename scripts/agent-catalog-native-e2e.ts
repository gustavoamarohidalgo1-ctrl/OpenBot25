import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import catalog from "../native/openbot-native/agent.json";
import { agentPromptLines } from "../src/backend/agent/agent-catalog";
import { nativeStringFilter } from "../src/backend/native-request";

const directory = resolve(import.meta.dirname, "../.openbot-build/agent-catalog-native-e2e");
const digest = createHash("sha256").update(JSON.stringify(catalog)).digest("hex");
const send = nativeStringFilter("openbot_native_agent_catalog_v1");
const sample = "Ñ 🦊\n@{other} $1\u0000";
let cases = 0;

function check(
  mode: string,
  name: string,
  fields: Record<string, string | string[] | boolean>,
  expected: readonly string[] | null,
) {
  const response = send(JSON.stringify([digest, mode, name, fields]));
  assert.equal(response, expected === null ? null : JSON.stringify(expected), `${mode} ${name}`);
  cases++;
}

function isPrompt(name: string): name is keyof typeof catalog.prompts {
  return Object.hasOwn(catalog.prompts, name);
}

type Fields = Record<string, string | string[] | boolean>;
type PromptLine = string | { readonly when: string; readonly yes: readonly PromptLine[]; readonly no: readonly PromptLine[] };

function expectedLines(lines: readonly PromptLine[], fields: Fields): string[] {
  return lines.flatMap((line) => {
    if (typeof line !== "string") return expectedLines(fields[line.when] === true ? line.yes : line.no, fields);
    const only = fields[/^@\{(\w+)\}$/u.exec(line)?.[1] ?? ""];
    if (Array.isArray(only)) return only;
    return [line.replace(/@\{(\w+)\}/gu, (_, key: string) => String(fields[key]))];
  });
}

for (const [name, prompt] of Object.entries(catalog.prompts)) {
  assert.ok(isPrompt(name));
  for (const flag of [true, false]) {
    const fields: Fields = {};
    for (const [key, type] of Object.entries(prompt.fields)) {
      if (type === "flag") fields[key] = flag;
      else if (type === "lines") fields[key] = flag ? [sample, key] : [];
      else fields[key] = flag ? sample + key : "";
    }
    const expected = expectedLines(prompt.lines, fields);
    assert.deepEqual(agentPromptLines(name, fields), expected, name);
    check("prompt", name, fields, expected);
    check("prompt", name, { ...fields, extra: true }, null);
  }
}
for (const [name, response] of Object.entries(catalog.responses)) {
  const fields = Object.fromEntries(Object.keys(response.fields).map((key) => [key, sample + key]));
  check("response", name, { ...fields, extra: true }, null);
}

const fragments: Record<string, string> = catalog.fragments;
for (const [name, group] of Object.entries(catalog.tools)) {
  const descriptions = Object.values(group).map((template) =>
    template.replace(/@\{(\w+)\}/gu, (_, key: string) => {
      const value = fragments[key];
      assert.ok(value);
      return value;
    }),
  );
  check("tools", name, {}, descriptions);
}
for (const [name, group] of Object.entries(catalog.selectors)) {
  for (const [label, values] of Object.entries(group)) {
    for (const value of values) check("select", name, { value }, [label]);
  }
  check("select", name, { value: sample }, []);
}

const inactive = Object.fromEntries(Object.keys(catalog.refusal).map((signal) => [signal, false]));
const session = { ...inactive, provider: "opencode", imageLimitRepeated: false };
check("refusal", "session", session, []);
for (const [signal, code] of Object.entries(catalog.refusal)) {
  check("refusal", "session", { ...session, [signal]: true }, [code]);
}
check("refusal", "session", { ...session, foreign: true, imageCount: true }, ["foreignReasoning"]);
check("refusal", "session", { ...session, imageCount: true, imageLimitRepeated: true }, ["imageCountRepeated"]);
check("refusal", "session", { ...session, provider: "claude", opencodeUnreadable: true }, []);
check("prompt", "missing", {}, null);
check("prompt", "providerExit", { userLanguageLine: false }, null);
assert.equal(send(JSON.stringify(["stale", "tools", "crm", {}])), null);

mkdirSync(directory, { recursive: true });
const report = JSON.stringify({ cases, digest, staleRejected: true });
writeFileSync(resolve(directory, "report.json"), `${report}\n`);
process.stdout.write(`${report}\n`);
