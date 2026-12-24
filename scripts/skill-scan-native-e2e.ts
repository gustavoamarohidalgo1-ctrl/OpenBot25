import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Effect } from "effect";
import { listHomeSkills, skillFolderNames, userSkillFolderNames } from "../src/backend/home-skills";

const outDir = join(import.meta.dir, "..", ".openbot-build", "skill-scan-native-e2e");
const homeDir = join(outDir, "home");
const root = join(homeDir, ".agents", "skills");
mkdirSync(root, { recursive: true });

function writeSkill(slug: string, text: string): void {
  mkdirSync(join(root, slug), { recursive: true });
  writeFileSync(join(root, slug, "SKILL.md"), text);
}

writeSkill("alpha", "---\nname: alpha\ndescription: Alpha skill.\n---\nBody\n");
mkdirSync(join(root, "beta"), { recursive: true });
writeSkill(".hidden", "---\nname: .hidden\ndescription: Hidden.\n---\nBody\n");
mkdirSync(join(root, "gamma", "SKILL.md"), { recursive: true });
writeSkill("delta", "---\nname: delta\ndescription: Delta skill.\n---\nBody\n");
writeFileSync(join(root, "delta", ".openbot-managed.json"), "{}");
writeSkill("epsilon", "x".repeat(300 * 1024));
mkdirSync(join(root, "zeta"), { recursive: true });
writeFileSync(join(root, "zeta", "SKILL.md"), Buffer.from([0xff, 0xfe, 0x61, 0x0a]));
writeSkill("eta", "");
writeSkill("foo.openbot-bar", "---\nname: foo.openbot-bar\ndescription: Marker name skill.\n---\nBody\n");
writeFileSync(join(root, "plain-file.txt"), "not a folder");

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

async function compareNames(
  name: string,
  run: (directory: string) => Effect.Effect<Set<string> | string[], never>,
): Promise<void> {
  process.env.OPENBOT_SKILL_SCAN_DISABLED = "1";
  const expected = await Effect.runPromise(run(root));
  delete process.env.OPENBOT_SKILL_SCAN_DISABLED;
  const native = await Effect.runPromise(run(root));
  process.env.OPENBOT_SKILL_SCAN_DISABLED = "1";
  const fallback = await Effect.runPromise(run(root));
  delete process.env.OPENBOT_SKILL_SCAN_DISABLED;
  const expectedList = [...expected];
  results.push({
    name,
    pass:
      JSON.stringify(expectedList) === JSON.stringify([...native]) &&
      JSON.stringify(expectedList) === JSON.stringify([...fallback]),
  });
}

await compareNames("folder-names", (directory) => skillFolderNames(directory));
await compareNames("user-folder-names", (directory) => userSkillFolderNames(directory));

const previousHome = process.env.HOME;
process.env.HOME = homeDir;
process.env.OPENBOT_SKILL_SCAN_DISABLED = "1";
const expectedList = await Effect.runPromise(listHomeSkills());
delete process.env.OPENBOT_SKILL_SCAN_DISABLED;
const nativeList = await Effect.runPromise(listHomeSkills());
process.env.OPENBOT_SKILL_SCAN_DISABLED = "1";
const fallbackList = await Effect.runPromise(listHomeSkills());
delete process.env.OPENBOT_SKILL_SCAN_DISABLED;
if (previousHome === undefined) delete process.env.HOME;
else process.env.HOME = previousHome;
results.push({
  name: "list-home-skills",
  pass:
    JSON.stringify(expectedList) === JSON.stringify(nativeList) &&
    JSON.stringify(expectedList) === JSON.stringify(fallbackList),
});

const failed = results.filter((entry) => !entry.pass);
mkdirSync(outDir, { recursive: true });
const report = { total: results.length, failed: failed.length, results, expectedList, nativeList };
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} skill scan case(s) differ. See ${join(outDir, "report.json")}`);
}
