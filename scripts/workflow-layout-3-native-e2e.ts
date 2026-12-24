import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { operations as workflowLayoutOps } from "../src/backend/workflows/workflow-layout-native";

const outDir = join(import.meta.dir, "..", ".openbot-build", "workflow-layout-3-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}

const cases: {
  label: string;
  runtimeFields: unknown;
  name: string;
  nameKey: string;
  isGithubTrigger: boolean;
  repositories: string[];
  expected: unknown;
}[] = [
  {
    label: "named",
    runtimeFields: { prompt: "hi" },
    name: "My Step",
    nameKey: "name",
    isGithubTrigger: false,
    repositories: [],
    expected: { prompt: "hi", name: "My Step" },
  },
  {
    label: "unnamed",
    runtimeFields: { prompt: "hi" },
    name: "",
    nameKey: "name",
    isGithubTrigger: false,
    repositories: [],
    expected: { prompt: "hi" },
  },
  {
    label: "github-repos",
    runtimeFields: { trigger: "github", repositories: "stale" },
    name: "",
    nameKey: "name",
    isGithubTrigger: true,
    repositories: ["o/r", "x/y"],
    expected: { trigger: "github", repositories: "o/r\nx/y" },
  },
  {
    label: "github-empty",
    runtimeFields: { trigger: "github", repositories: "stale" },
    name: "",
    nameKey: "name",
    isGithubTrigger: true,
    repositories: [],
    expected: { trigger: "github" },
  },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  const native = parseNative(
    workflowLayoutOps.readFieldsNative({
      runtimeFields: entry.runtimeFields,
      name: entry.name,
      nameKey: entry.nameKey,
      isGithubTrigger: entry.isGithubTrigger,
      repositories: entry.repositories,
    }),
  );
  results.push({
    name: entry.label,
    pass: JSON.stringify(native) === JSON.stringify(entry.expected),
    nativeUsed: native !== undefined,
  });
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
  throw new Error(`${report.failed} workflow layout 3 case(s) differ. See ${join(outDir, "report.json")}`);
}
