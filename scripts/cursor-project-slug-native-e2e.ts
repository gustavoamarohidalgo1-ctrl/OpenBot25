import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeAdapter } from "../src/backend/native-request";

const { cursorProjectSlugNative } = nativeAdapter("cursor-project-slug").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "cursor-project-slug-native-e2e");

const cases = [
  { name: "plain", path: "/home/user/project", expected: "home-user-project" },
  { name: "mixed-separators", path: "/home/user/my.project_v2", expected: "home-user-my-project-v2" },
  { name: "windows-path", path: "C:\\Users\\test\\proj", expected: "C-Users-test-proj" },
  { name: "runs", path: "/a--b//c..d", expected: "a-b-c-d" },
  { name: "trailing-dash", path: "/trailing-", expected: "trailing" },
  { name: "leading-dash", path: "/-leading", expected: "leading" },
  { name: "empty", path: "", expected: "" },
  { name: "root-only", path: "/", expected: "" },
  { name: "unicode", path: "café-projet", expected: "caf-projet" },
  { name: "spaces-dots", path: "/a/b_c d.e", expected: "a-b-c-d-e" },
];

const results = cases.map(({ name, path, expected }) => {
  const actual = cursorProjectSlugNative(path);
  return { name, expected, actual, pass: actual === expected };
});
const failed = results.filter((entry) => !entry.pass).length;
const report = { total: results.length, failed, cases: results };
mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed })}\n`);
if (failed > 0) {
  throw new Error(`${failed} cursor project slug case(s) differ. See ${join(outDir, "report.json")}`);
}
