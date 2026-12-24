import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isPathInside } from "../src/backend/path-containment";

const outDir = join(import.meta.dir, "..", ".openbot-build", "path-containment-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

interface Case {
  readonly name: string;
  readonly root: string;
  readonly target: string;
  readonly inside: boolean;
}

const cases: Case[] = [
  { name: "equal", root: "/a/b", target: "/a/b", inside: true },
  { name: "child", root: "/a/b", target: "/a/b/c/d", inside: true },
  { name: "sibling-prefix", root: "/a/b", target: "/a/b2", inside: false },
  { name: "parent", root: "/a/b/c", target: "/a/b", inside: false },
  { name: "root-slash", root: "/", target: "/x/y", inside: true },
  { name: "target-slash", root: "/a", target: "/", inside: false },
  { name: "trailing-slash-root", root: "/a/b/", target: "/a/b", inside: true },
  { name: "trailing-slash-target", root: "/a/b", target: "/a/b/", inside: true },
  { name: "dot-in-root", root: "/a/./b", target: "/a/b/c", inside: true },
  { name: "dot-in-target", root: "/a/b", target: "/a/./b/c", inside: true },
  { name: "dotdot-inside", root: "/a/b", target: "/a/x/../b/c", inside: true },
  { name: "dotdot-escape", root: "/a/b", target: "/a/b/../../etc", inside: false },
  { name: "dotdot-above-root", root: "/a", target: "/../../etc/passwd", inside: false },
  { name: "duplicate-slashes", root: "//a//b", target: "/a/b/c", inside: true },
  { name: "unicode-segments", root: "/home/café/日本", target: "/home/café/日本/ファイル.txt", inside: true },
  { name: "backslash-segment", root: "/a/b", target: "/a/b/c\\d", inside: true },
  { name: "deep-child", root: "/a", target: "/a/b/c/d/e/f", inside: true },
  { name: "dotdot-in-root", root: "/a/x/../b", target: "/a/b/c", inside: true },
  { name: "empty-target", root: "/a/b", target: "", inside: false },
  { name: "relative-root", root: "a/b", target: "/a/b/c", inside: false },
  { name: "relative-target", root: "/a/b", target: "a/b/c", inside: false },
  { name: "win32-strings-posix-host", root: "C:\\a", target: "C:\\a\\b", inside: false },
];

const results: CaseResult[] = [];
for (const { name, root, target, inside } of cases) {
  results.push({ name, pass: isPathInside(root, target) === inside });
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} path containment case(s) differ. See ${join(outDir, "report.json")}`);
}
