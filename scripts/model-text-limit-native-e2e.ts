import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { BROWSER_VALUE_MORE, boundedScriptValue, cutModelText, cutStringValue } from "../src/backend/model-text-limit";

const outDir = join(import.meta.dir, "..", ".openbot-build", "model-text-limit-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown, expected: unknown): void {
  results.push({ name, pass: isDeepStrictEqual(run(), expected), nativeUsed: true });
}

const cut = (text: string, length: number, more: string) => ({
  text,
  note: `[OpenBot cut this result: you got the first ${text.length} of ${length} characters. ${more}]`,
});
const again = (end: number) =>
  `To read more, return the same string from its character ${end}. When the string was a slice from offset N, the next slice starts at N + ${end}.`;
const more = (end: number): string => `MORE:${end}`;

compare(
  "cut-fits",
  () => cutModelText("hello", 10, more),
  null,
);
compare(
  "cut-exact-limit",
  () => cutModelText("0123456789", 10, more),
  null,
);
compare(
  "cut-over-by-one",
  () => cutModelText("0123456789a", 10, more),
  cut("0123456789", 11, "MORE:10"),
);
compare(
  "cut-limit-zero",
  () => cutModelText("abc", 0, more),
  cut("", 3, "MORE:0"),
);
compare(
  "cut-empty-limit-zero",
  () => cutModelText("", 0, more),
  null,
);
compare(
  "cut-long-ascii",
  () => cutModelText("a".repeat(20000), 16000, more),
  cut("a".repeat(16000), 20000, "MORE:16000"),
);
compare(
  "cut-escapes",
  () => cutModelText('a"b\\c\nd\te', 5, more),
  cut('a"b\\c', 9, "MORE:5"),
);
compare(
  "cut-surrogate",
  () => cutModelText(`${"a".repeat(9)}😀${"b".repeat(10)}`, 10, more),
  cut("a".repeat(9), 21, "MORE:9"),
);
compare(
  "cut-unicode",
  () => cutModelText("café résumé naïve façade", 5, more),
  cut("café ", 24, "MORE:5"),
);

compare(
  "string-fits",
  () => cutStringValue("hello"),
  null,
);
compare(
  "string-long-ascii",
  () => cutStringValue("a".repeat(20000)),
  cut("a".repeat(15998), 20000, again(15998)),
);
compare(
  "string-quotes",
  () => cutStringValue(`${'"'.repeat(5000)}${"a".repeat(10000)}`),
  cut(`${'"'.repeat(5000)}${"a".repeat(5998)}`, 15000, again(10998)),
);
compare(
  "string-backslashes",
  () => cutStringValue("\\".repeat(8000)),
  cut("\\".repeat(7999), 8000, again(7999)),
);
compare(
  "string-newlines",
  () => cutStringValue(`${"\n".repeat(9000)}${"x".repeat(5000)}`),
  cut("\n".repeat(7999), 14000, again(7999)),
);
compare(
  "string-control-chars",
  () => cutStringValue("\u0001".repeat(3000)),
  cut("\u0001".repeat(2666), 3000, again(2666)),
);
compare(
  "string-unicode",
  () => cutStringValue("café".repeat(5000)),
  cut(`${"café".repeat(3999)}ca`, 20000, again(15998)),
);
compare(
  "string-emoji",
  () => cutStringValue("😀".repeat(5000)),
  null,
);
compare("string-emoji-at-limit", () => cutStringValue("😀".repeat(7999)), null);
compare(
  "string-emoji-over-limit",
  () => cutStringValue(`a${"😀".repeat(8000)}`),
  cut(`a${"😀".repeat(7998)}`, 16001, again(15997)),
);
const spanish = 'La "canción" de José 😀 cafe\u0301 “hola”\u00a0\u2028\n';
compare("bounded-spanish-object", () => boundedScriptValue({ año: [spanish, 1, null, true], "😀": { ñ: spanish } }), {});

compare(
  "bounded-undefined",
  () => boundedScriptValue(undefined),
  {},
);
compare(
  "bounded-small-object",
  () => boundedScriptValue({ a: 1 }),
  {},
);
compare(
  "bounded-small-string",
  () => boundedScriptValue("hello"),
  {},
);
const bigObject = JSON.stringify({ data: "x".repeat(25000) });
const objectCut = cut(bigObject.slice(0, 15995), bigObject.length, BROWSER_VALUE_MORE(15995));
compare("bounded-big-object", () => boundedScriptValue({ data: "x".repeat(25000) }), {
  value: objectCut.text,
  valueCut: objectCut.note,
});
const numbers = Array.from({ length: 5000 }, (_, i) => i * 7);
const bigArray = JSON.stringify(numbers);
const arrayCut = cut(bigArray.slice(0, 15998), bigArray.length, BROWSER_VALUE_MORE(15998));
compare("bounded-big-array", () => boundedScriptValue(numbers), { value: arrayCut.text, valueCut: arrayCut.note });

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
  throw new Error(`${report.failed} model text limit case(s) differ. See ${join(outDir, "report.json")}`);
}
