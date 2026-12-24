import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { SKILL_DESCRIPTION_MAX_LENGTH } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import { parse as parseYaml } from "yaml";
import { runNativeProcess } from "../src/backend/native-process";
import { readSkillFrontmatters } from "../src/backend/skill-frontmatter";

type SkillFrontmatterChecked = ReturnType<typeof readSkillFrontmatters>[number];

function readSkillFrontmatter(text: string, slug: string): SkillFrontmatterChecked {
  const frontmatter = /^\uFEFF?---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/u.exec(text)?.[1];
  if (frontmatter === undefined) return { problem: "frontmatterMissing" };
  let metadata: unknown;
  try {
    metadata = parseYaml(frontmatter);
  } catch {
    return { problem: "frontmatterInvalid" };
  }
  if (!isDynamicRecord(metadata)) return { problem: "frontmatterInvalid" };
  const description = isString(metadata.description) ? metadata.description.trim() : "";
  if (!description || description.length > SKILL_DESCRIPTION_MAX_LENGTH) return { problem: "descriptionLength" };
  if (metadata.name !== slug) return { description, problem: "nameMismatch" };
  return { description };
}


const outDir = join(import.meta.dir, "..", ".openbot-build", "skill-frontmatter-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CorpusCase {
  readonly name: string;
  readonly slug: string;
  readonly text: string;
}

function skill(_slug: string, lines: string[]): string {
  return `---\n${lines.join("\n")}\n---\nBody text.\n`;
}

const longDescription = "a".repeat(1025);
const emoji512 = "😀".repeat(512);
const emoji513 = "😀".repeat(513);

const corpus: CorpusCase[] = [
  { name: "simple-valid", slug: "alpha", text: skill("alpha", ["name: alpha", "description: Does alpha things."]) },
  { name: "reversed-order", slug: "alpha", text: skill("alpha", ["description: Does things.", "name: alpha"]) },
  {
    name: "plain-multiline",
    slug: "alpha",
    text: skill("alpha", ["name: alpha", "description: first part", "  second part continues"]),
  },
  {
    name: "double-quoted-escapes",
    slug: "alpha",
    text: skill("alpha", ["name: alpha", 'description: Says \\"hi\\" and \\\\ done']),
  },
  { name: "single-quoted-quote", slug: "alpha", text: skill("alpha", ["name: alpha", "description: 'It''s fine'"]) },
  {
    name: "block-literal",
    slug: "alpha",
    text: skill("alpha", ["name: alpha", "description: |", "  Line one", "  Line two"]),
  },
  {
    name: "block-folded-blank",
    slug: "alpha",
    text: skill("alpha", ["name: alpha", "description: >", "  Folded one", "  folded two", "", "  New paragraph"]),
  },
  { name: "block-strip", slug: "alpha", text: skill("alpha", ["name: alpha", "description: |-", "  Stripped ending"]) },
  { name: "block-keep", slug: "alpha", text: skill("alpha", ["name: alpha", "description: |+", "  Kept ending", ""]) },
  { name: "trailing-comment", slug: "alpha", text: skill("alpha", ["name: alpha", "description: Value # a comment"]) },
  { name: "hash-in-quotes", slug: "alpha", text: skill("alpha", ["name: alpha", 'description: "has # hash"']) },
  {
    name: "unknown-key-before",
    slug: "alpha",
    text: skill("alpha", ["version: 1", "name: alpha", "description: Known."]),
  },
  {
    name: "unknown-nested-before",
    slug: "alpha",
    text: skill("alpha", ["metadata:", "  nested: value", "name: alpha", "description: Known."]),
  },
  { name: "crlf", slug: "alpha", text: "---\r\nname: alpha\r\ndescription: Carriage returns.\r\n---\r\nBody\r\n" },
  { name: "bom", slug: "alpha", text: `\uFEFF${skill("alpha", ["name: alpha", "description: With bom."])}` },
  { name: "missing-frontmatter", slug: "alpha", text: "Just a body without frontmatter.\n" },
  { name: "unclosed-frontmatter", slug: "alpha", text: "---\nname: alpha\ndescription: Never closed.\n" },
  { name: "empty-frontmatter", slug: "alpha", text: "---\n---\nBody\n" },
  {
    name: "description-too-long",
    slug: "alpha",
    text: skill("alpha", ["name: alpha", `description: ${longDescription}`]),
  },
  { name: "description-emoji-512", slug: "alpha", text: skill("alpha", ["name: alpha", `description: ${emoji512}`]) },
  { name: "description-emoji-513", slug: "alpha", text: skill("alpha", ["name: alpha", `description: ${emoji513}`]) },
  { name: "name-mismatch", slug: "alpha", text: skill("alpha", ["name: beta", "description: Wrong name."]) },
  {
    name: "quoted-name-space",
    slug: "alpha",
    text: skill("alpha", ['name: "alpha "', "description: Trailing space name."]),
  },
  { name: "numeric-description", slug: "alpha", text: skill("alpha", ["name: alpha", "description: 123"]) },
  { name: "bool-description", slug: "alpha", text: skill("alpha", ["name: alpha", "description: true"]) },
  { name: "null-description", slug: "alpha", text: skill("alpha", ["name: alpha", "description: ~"]) },
  { name: "empty-description", slug: "alpha", text: skill("alpha", ["name: alpha", "description:"]) },
  { name: "numeric-name", slug: "alpha", text: skill("alpha", ["name: 42", "description: Numeric name."]) },
  { name: "missing-description-key", slug: "alpha", text: skill("alpha", ["name: alpha"]) },
  { name: "flow-description", slug: "alpha", text: skill("alpha", ["name: alpha", "description: [a, b]"]) },
  {
    name: "duplicate-description",
    slug: "alpha",
    text: skill("alpha", ["name: alpha", "description: One.", "description: Two."]),
  },
  { name: "anchor-description", slug: "alpha", text: skill("alpha", ["name: alpha", "description: &a Anchored."]) },
  { name: "flow-multiline", slug: "alpha", text: skill("alpha", ["name: alpha", "description: [one,", "  two]"]) },
  { name: "tab-indent", slug: "alpha", text: "---\nname: alpha\n\tdescription: Tabbed.\n---\nBody\n" },
  { name: "list-document", slug: "alpha", text: "---\n- one\n- two\n---\nBody\n" },
  { name: "plain-document", slug: "alpha", text: "---\njust text\n---\nBody\n" },
  {
    name: "plain-colon-inside",
    slug: "alpha",
    text: skill("alpha", ["name: alpha", "description: Ratio: fifty percent"]),
  },
  {
    name: "quoted-colon-inside",
    slug: "alpha",
    text: skill("alpha", ["name: alpha", 'description: "Ratio: fifty percent"']),
  },
  { name: "single-unterminated", slug: "alpha", text: skill("alpha", ["name: alpha", "description: 'never closed"]) },
  { name: "double-bad-escape", slug: "alpha", text: skill("alpha", ["name: alpha", 'description: "bad \\q escape"']) },
  { name: "closing-at-eof", slug: "alpha", text: "---\nname: alpha\ndescription: Ends at closing.\n---" },
  {
    name: "not-closing-line-inside",
    slug: "alpha",
    text: "---\nname: alpha\ndescription: |\n  ---\n  still content\n---\nBody\n",
  },
  { name: "plain-ends-colon", slug: "alpha", text: skill("alpha", ["name: alpha", "description: Done:"]) },
];

function canonical(result: SkillFrontmatterChecked): { description: string | null; problem: string | null } {
  return { description: result.description ?? null, problem: result.problem ?? null };
}

function sameResult(left: SkillFrontmatterChecked, right: SkillFrontmatterChecked): boolean {
  const a = canonical(left);
  const b = canonical(right);
  return a.description === b.description && a.problem === b.problem;
}

const binary = join(
  import.meta.dir,
  "../native/target/release",
  process.platform === "win32" ? "openbot-skill-frontmatter.exe" : "openbot-skill-frontmatter",
);
if (!existsSync(binary)) {
  throw new Error(
    "openbot-skill-frontmatter binary not found. Run: cargo build --release -p openbot-skill-frontmatter",
  );
}

const items = corpus.map((entry) => ({ text: entry.text, slug: entry.slug }));
const directOutput = await Effect.runPromise(
  runNativeProcess({
    binaryPath: binary,
    input: `${JSON.stringify({ items })}\n`,
    deadlineMs: 15_000,
    outputLimitBytes: 8 * 1024 * 1024,
  }),
);
const directParsed = JSON.parse(directOutput.stdout.trim());
if (!isDynamicRecord(directParsed) || directParsed.ok !== true || !isDynamicRecord(directParsed.result)) {
  throw new Error("direct binary answer has no result");
}
const directArray = directParsed.result.results;
if (!Array.isArray(directArray) || directArray.length !== corpus.length) {
  throw new Error("direct binary result length differs from the corpus");
}
const directResults: DynamicRecord[] = [];
for (const entryValue of directArray) {
  if (!isDynamicRecord(entryValue)) throw new Error("direct binary entry is invalid");
  directResults.push(entryValue);
}

const checkedAll = readSkillFrontmatters(items);

const endEarly = (script: string) =>
  runNativeProcess({ binaryPath: process.execPath, args: ["-e", script], input: "x".repeat(4_000_000) });
const earlyEnd = await Effect.runPromise(Effect.flip(endEarly("process.exit(3)")));
if (!earlyEnd.message.includes("code 3")) throw new Error(`early end of the process gives: ${earlyEnd.message}`);
const earlySuccess = await Effect.runPromise(endEarly("console.log('done')"));
if (earlySuccess.stdout !== "done\n") throw new Error(`early success of the process gives: ${earlySuccess.stdout}`);

interface CaseResult {
  readonly name: string;
  readonly expected: ReturnType<typeof canonical>;
  readonly direct: DynamicRecord;
  readonly fellBack: boolean;
  readonly pass: boolean;
}

const cases: CaseResult[] = [];
let nativeResolved = 0;
for (const [index, entry] of corpus.entries()) {
  const expected = readSkillFrontmatter(entry.text, entry.slug);
  const direct = directResults[index];
  if (!direct) throw new Error("direct binary entry is missing");
  const fellBack = direct.fallback === true;
  if (!fellBack) nativeResolved += 1;
  const expectedCanonical = canonical(expected);
  const directCanonical = {
    description: typeof direct.description === "string" ? direct.description : null,
    problem: typeof direct.problem === "string" ? direct.problem : null,
  };
  const directMatches =
    fellBack ||
    (directCanonical.description === expectedCanonical.description &&
      directCanonical.problem === expectedCanonical.problem);
  const checked = checkedAll[index];
  const pass =
    directMatches &&
    checked !== undefined &&
    sameResult(expected, checked);
  cases.push({ name: entry.name, expected: expectedCanonical, direct, fellBack, pass });
}

const failed = cases.filter((entry) => entry.pass !== true);
const report = {
  binary,
  total: cases.length,
  failed: failed.length,
  nativeResolved,
  nativeFallback: cases.length - nativeResolved,
  cases,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: cases.length, failed: failed.length, nativeResolved, nativeFallback: cases.length - nativeResolved }, null, 2)}\n`,
);
if (failed.length > 0) {
  throw new Error(`${failed.length} skill frontmatter case(s) differ. See ${join(outDir, "report.json")}`);
}
