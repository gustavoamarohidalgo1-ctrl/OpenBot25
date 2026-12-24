import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { visualPageText } from "../src/backend/agent/visual-page-text";

const outDir = join(import.meta.dir, "..", ".openbot-build", "visual-page-text-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean): void {
  results.push({ name, pass });
}

interface TextCase {
  readonly name: string;
  readonly html: string;
  readonly expected: string;
}

const cases: TextCase[] = [
  { name: "plain-text", html: "hello world", expected: "hello world" },
  { name: "block-paragraphs", html: "<p>One</p><p>Two</p>", expected: "One\nTwo" },
  { name: "inline-tags", html: "a <b>bold</b> c", expected: "a bold c" },
  {
    name: "table-cells",
    html: "<table><tr><td>A</td><td>B</td></tr><tr><th>H1</th><th>H2</th></tr></table>",
    expected: "A B\nH1 H2",
  },
  { name: "script-hidden", html: "<script>var x = 1;</script>Visible", expected: "Visible" },
  { name: "script-uppercase", html: "<SCRIPT>var x = 1;</SCRIPT>Visible", expected: "Visible" },
  { name: "style-hidden", html: "<style>.a{color:red}</style>Styled", expected: "Styled" },
  { name: "template-hidden", html: "<template><p>inside</p></template>Outside", expected: "Outside" },
  { name: "head-closed", html: "<html><head><title>T</title></head><body>Body</body></html>", expected: "Body" },
  { name: "head-body-lookahead", html: "<head><title>T</title><body>Body text</body>", expected: "Body text" },
  { name: "comment", html: "a <!-- comment --> b", expected: "a b" },
  { name: "comment-unterminated", html: "a <!-- never ends", expected: "a" },
  { name: "quoted-attr-bracket", html: '<a title="x > y">link</a>', expected: "link" },
  { name: "quoted-attr-lt", html: "<a title='a < b'>go</a>", expected: "go" },
  { name: "stray-angle", html: "1 < 2 and 3 > 2", expected: "1 < 2 and 3 > 2" },
  { name: "doctype", html: "<!DOCTYPE html><p>Hi</p>", expected: "Hi" },
  { name: "named-entities", html: "&amp; &lt; &gt; &quot; &apos; end", expected: "& < > \" ' end" },
  { name: "numeric-entities", html: "&#65;&#x42;&#x1f600;", expected: "AB😀" },
  { name: "unknown-entity", html: "&unknown; &amp text", expected: "&unknown; &amp text" },
  { name: "invalid-numeric-entity", html: "&#0; &#x110000;", expected: "&#0; &#x110000;" },
  { name: "surrogate-entity", html: "&#xD800;", expected: "\ufffd" },
  { name: "whitespace-collapse", html: "a  b\n\n\tc   d", expected: "a b\nc d" },
  { name: "list-items", html: "<ul><li>one</li><li>two</li></ul>", expected: "one\ntwo" },
  { name: "empty-input", html: "", expected: "" },
  { name: "tags-only", html: "<div></div>", expected: "<div></div>" },
  { name: "unclosed-tag", html: "<p>open text", expected: "open text" },
  { name: "unclosed-script", html: "<script>never closed", expected: "<script>never closed" },
  { name: "script-close-spaces", html: "<script>x</script  >after", expected: "after" },
  { name: "accents", html: "café text", expected: "café text" },
];

for (const entry of cases) {
  record(entry.name, visualPageText(entry.html) === entry.expected);
}

record("surrogate-entity-pair", visualPageText("<p>canción &#55357;&#56832;</p>") === "canción 😀");
record("spanish-nbsp", visualPageText("<h1>Año\u00a0“nuevo”</h1><p>más&nbsp;😀</p>") === "Año “nuevo”\nmás 😀");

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
  throw new Error(`${report.failed} visual page text case(s) differ. See ${join(outDir, "report.json")}`);
}
