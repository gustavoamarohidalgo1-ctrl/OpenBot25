import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { homeSkillRoot, homeSkillTagId } from "../src/backend/home-skills";
import { nativeInlineAdapter } from "../src/backend/native-request";
const { homeSkillRootNative } = nativeInlineAdapter("home-skills", "openbot_native_home_skills_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "home-skills-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const roots: ReadonlyArray<readonly [string, string]> = [
  [
    "/Users/x",
    "/Users/x/.agents/skills"
  ],
  [
    "/Users/x/",
    "/Users/x/.agents/skills"
  ],
  [
    "/",
    "/.agents/skills"
  ],
  [
    "",
    ".agents/skills"
  ],
  [
    "relative/path",
    "relative/path/.agents/skills"
  ],
  [
    "C:\\Users\\x",
    "C:\\Users\\x/.agents/skills"
  ],
  [
    "//server/share",
    "/server/share/.agents/skills"
  ],
  [
    "/home/u/.",
    "/home/u/.agents/skills"
  ],
  [
    "/a/../b",
    "/b/.agents/skills"
  ],
  [
    "../x",
    "../x/.agents/skills"
  ],
  [
    "./y",
    "y/.agents/skills"
  ],
  [
    "a//b",
    "a/b/.agents/skills"
  ]
];
for (const [index, [home, expected]] of roots.entries()) {
  results.push({ name: `root-${index}`, pass: homeSkillRoot(home) === expected });
}
results.push({ name: "root-default", pass: homeSkillRoot() === join(homedir(), ".agents", "skills") });

const tags: ReadonlyArray<readonly [string, string]> = [
  [
    "my-skill",
    "home:my-skill"
  ],
  [
    "a/b",
    "home:a/b"
  ],
  [
    "..",
    "home:.."
  ],
  [
    ".",
    "home:."
  ],
  [
    "",
    "home:"
  ],
  [
    "café",
    "home:café"
  ],
  [
    "a\\b",
    "home:a\\b"
  ],
  [
    "with space",
    "home:with space"
  ],
  [
    "UPPER_case-1",
    "home:UPPER_case-1"
  ]
];
for (const [index, [slug, expected]] of tags.entries()) {
  results.push({ name: `tag-id-${index}`, pass: homeSkillTagId(slug) === expected });
}

results.push({
  name: "direct-root-facade",
  pass: homeSkillRootNative("/home/u", ".agents/skills", "/") === "/home/u/.agents/skills",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} home-skills case(s) differ. See ${join(outDir, "report.json")}`);
}
