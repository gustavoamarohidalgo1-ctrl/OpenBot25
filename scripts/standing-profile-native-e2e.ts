import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentSummary } from "@openbot/contracts/ipc";
import { standingProfileChanged } from "../src/backend/agent/profile-save";
import { nativeAdapter } from "../src/backend/native-request";

const { standingProfileChangedNative } = nativeAdapter("agent/standing-profile").required;
const outDir = join(import.meta.dir, "..", ".openbot-build", "standing-profile-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function summary(overrides: Partial<AgentSummary>): AgentSummary {
  return JSON.parse(
    JSON.stringify({
      id: "agent-1",
      name: "Helper",
      title: "Assistant",
      description: "Does things",
      workspacePath: "/tmp/ws",
      provider: "codex",
      access: "full",
      ...overrides,
    }),
  );
}

function defaults(overrides: { readonly commitCoAuthor?: boolean }): Parameters<typeof standingProfileChanged>[2] {
  return JSON.parse(JSON.stringify({ commitCoAuthor: true, ...overrides }));
}

const base = summary({});
const cases: {
  name: string;
  previous: AgentSummary | null;
  agent: AgentSummary;
  defaults: Parameters<typeof standingProfileChanged>[2];
  previousDefaults: Parameters<typeof standingProfileChanged>[2];
}[] = [
  { name: "no-previous", previous: null, agent: base, defaults: defaults({}), previousDefaults: defaults({}) },
  { name: "identical", previous: base, agent: summary({}), defaults: defaults({}), previousDefaults: defaults({}) },
  {
    name: "name-changed",
    previous: base,
    agent: summary({ name: "Other" }),
    defaults: defaults({}),
    previousDefaults: defaults({}),
  },
  {
    name: "provider-changed",
    previous: base,
    agent: summary({ provider: "claude" }),
    defaults: defaults({}),
    previousDefaults: defaults({}),
  },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  process.env.OPENBOT_STANDING_PROFILE_DISABLED = "1";
  const expected = standingProfileChanged(entry.previous, entry.agent, entry.defaults, entry.previousDefaults);
  delete process.env.OPENBOT_STANDING_PROFILE_DISABLED;
  const wired = standingProfileChanged(entry.previous, entry.agent, entry.defaults, entry.previousDefaults);
  process.env.OPENBOT_STANDING_PROFILE_DISABLED = "1";
  const fallback = standingProfileChanged(entry.previous, entry.agent, entry.defaults, entry.previousDefaults);
  delete process.env.OPENBOT_STANDING_PROFILE_DISABLED;
  const native =
    entry.previous === null
      ? undefined
      : standingProfileChangedNative({
          nameChanged: entry.previous.name !== entry.agent.name,
          titleChanged: entry.previous.title !== entry.agent.title,
          descriptionChanged: entry.previous.description !== entry.agent.description,
          workspaceChanged: entry.previous.workspacePath !== entry.agent.workspacePath,
          providerChanged: entry.previous.provider !== entry.agent.provider,
          accessChanged: false,
          foldersChanged: false,
          excludedChanged: false,
          computerUseChanged: false,
          memoryChanged: false,
          automationChanged: false,
          quickAckChanged: false,
          commitCoAuthorChanged: false,
        });
  const pass = wired === expected && fallback === expected && (native === undefined || native === expected);
  results.push({ name: entry.name, pass, nativeUsed: native !== undefined });
}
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
  throw new Error(`${report.failed} standing profile case(s) differ. See ${join(outDir, "report.json")}`);
}
