import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { answerFilePaths } from "../src/backend/agent/answer-file-paths";

const outDir = join(import.meta.dir, "..", ".openbot-build", "answer-file-paths-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

interface PathCase {
  readonly name: string;
  readonly text: string;
  readonly expected: readonly string[];
}

const cases: PathCase[] = [
  {
    name: "prose-trailing-punct-uppercase",
    text: "Saved /work/report.pdf and /work/photo.PNG.",
    expected: ["/work/report.pdf", "/work/photo.PNG"],
  },
  {
    name: "quoted-and-bracketed",
    text: 'Open "/work/a.txt" and (/work/b.md) and [/work/in.txt] now.',
    expected: ["/work/a.txt", "/work/b.md", "/work/in.txt"],
  },
  {
    name: "code-spans",
    text: "Run `/work/d.zip` then `~/code.txt` please.",
    expected: ["/work/d.zip", "~/code.txt"],
  },
  {
    name: "code-span-with-spaces",
    text: "See `/work/My File.TXT` for details.",
    expected: ["/work/My File.TXT"],
  },
  {
    name: "home-forms",
    text: "Home ~/docs/e.txt and ~user/docs/f.txt and ~ alone.",
    expected: ["~/docs/e.txt"],
  },
  {
    name: "windows-drives",
    text: "Files C:\\Users\\me\\file.txt and D:/docs/x.pdf done.",
    expected: ["C:\\Users\\me\\file.txt", "D:/docs/x.pdf"],
  },
  {
    name: "windows-code-span",
    text: "Path `C:\\code\\d.txt` here.",
    expected: ["C:\\code\\d.txt"],
  },
  {
    name: "file-url-decoded",
    text: "Link file:///work/my%20file.txt please.",
    expected: ["/work/my file.txt"],
  },
  {
    name: "file-url-malformed-percent",
    text: "Link file:///work/bad%zz.txt please.",
    expected: ["/work/bad%zz.txt"],
  },
  {
    name: "file-url-host-form",
    text: "Link file://host/x.txt please.",
    expected: [],
  },
  {
    name: "file-url-pass-order",
    text: "First /work/z.txt then file:///work/a.txt end.",
    expected: ["/work/a.txt", "/work/z.txt"],
  },
  {
    name: "unsupported-extensions",
    text: "Try /work/script.exe /work/noext /work/pic.svg /work/archive.tar.gz end.",
    expected: [],
  },
  {
    name: "trailing-punctuation-set",
    text: "List /work/a.txt, /work/b.md; /work/c.csv: done!",
    expected: ["/work/a.txt", "/work/b.md", "/work/c.csv"],
  },
  {
    name: "star-lookbehind",
    text: "Glob */work/star.txt* end.",
    expected: ["/work/star.txt"],
  },
  {
    name: "angle-lookbehind",
    text: "See </work/angle.txt> end.",
    expected: ["/work/angle.txt"],
  },
  {
    name: "multiline-span",
    text: "`/work/a.txt\n/work/b.txt` end.",
    expected: ["/work/a.txt", "/work/b.txt"],
  },
  {
    name: "relative-only",
    text: "Relative rel/a.txt and ./b.txt here.",
    expected: [],
  },
  {
    name: "duplicates-across-passes",
    text: "`/work/dup.txt` and /work/dup.txt again.",
    expected: ["/work/dup.txt"],
  },
  {
    name: "empty-text",
    text: "",
    expected: [],
  },
  {
    name: "no-paths",
    text: "Plain prose without any file paths.",
    expected: [],
  },
  {
    name: "unicode-path",
    text: "Le fichier /work/café.txt est là.",
    expected: ["/work/café.txt"],
  },
  {
    name: "spanish-no-paths",
    text: "¡Buenos días! ¿Cómo estás? Mañana tomaremos café.",
    expected: [],
  },
];

for (const entry of cases) {
  record(
    entry.name,
    same(answerFilePaths(entry.text), entry.expected),
    true,
  );
}

const orderCheck = answerFilePaths("First /work/z.txt then file:///work/a.txt end.");
record("direct:file-url-first-order", same(orderCheck, ["/work/a.txt", "/work/z.txt"]), orderCheck !== undefined);
const proseCheck = answerFilePaths("Saved /work/report.pdf and /work/photo.PNG.");
record("direct:prose", same(proseCheck, ["/work/report.pdf", "/work/photo.PNG"]), proseCheck !== undefined);

const spanishPaths = answerFilePaths("Guardé\u00a0/work/Música/canción.pdf 😀 y /work/año.txt.");
record("spanish-nbsp-folder", same(spanishPaths, ["/work/Música/canción.pdf", "/work/año.txt"]), true);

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
  throw new Error(`${report.failed} answer file path case(s) differ. See ${join(outDir, "report.json")}`);
}
