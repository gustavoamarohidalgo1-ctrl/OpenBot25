import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createDiagnosticStream } from "../src/backend/stderr-diagnostics";
import { nativeAdapter } from "../src/backend/native-request";
import type { DiagnosticPushState, DiagnosticPushResult } from "../src/backend/stderr-diagnostics-native-types";

const callNativeObject = nativeAdapter("stderr-diagnostics");
function pushDiagnosticNative(state: DiagnosticPushState, chunk: string, limit: number): DiagnosticPushResult | undefined { const result = callNativeObject.decode("pushDiagnosticNative", { op: "push", ...state, chunk, limit }); return result && result.cursor <= result.pending.length && result.quote.length === 1 ? result : undefined; }

const { shortenDiagnosticNative, stripAnsiNative } = nativeAdapter("stderr-diagnostics").required;
const outDir = join(import.meta.dir, "..", ".openbot-build", "stderr-diagnostics-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];
const ESC = String.fromCharCode(27);

function runStream(chunks: readonly string[], limit?: number): string[] {
  const messages: string[] = [];
  const stream = createDiagnosticStream({
    redact: (value: string) => value.split("SECRET").join("[x]"),
    emit: (message: string) => messages.push(message),
    ...(limit === undefined ? {} : { limit }),
  });
  for (const chunk of chunks) stream.push(chunk);
  stream.flush();
  return messages;
}

const dump = [
  "Error handling request {",
  "  jsonrpc: '2.0',",
  "  id: 3,",
  "  method: 'session/prompt',",
  "  params: { sessionId: 'abc', text: 'it is {open' }",
  "} {",
  "  code: -32603,",
  "  message: 'Internal error',",
  "  data: { details: '401 Unauthorized' }",
  "}",
].join("\n");

const expectedMessages: Record<string, string[]> = {
  "two-chunk-json-secret": ["ERROR request failed: {\"headers\":{\"X-Tenant\":\"[x]\"}}"],
  "multiline-payload": ["ERROR {\"headers\":\n{\"X-Tenant\":\"[x]\"},\"message\":\"request failed\"}", "plain line"],
  "undecided-wait": ["ERROR {\n\"headers\":\n{\"X-Tenant\":\"[x]\"},\"message\":\"request failed\"}"],
  "bracket-no-payload": ["the agent wrote {", "and then stopped"],
  "inspect-dump": [dump, "next line", "Error: can't {connect"],
  "complete-records-held-rest": ["first line", "second line", "{\"apiKey\":\"[x]\"}"],
  "flush-partial": ["the agent stopped"],
  "overflow-limit": ["ERROR request failed: {\"headers\":{\"X-Tenant\":\"", "plain line"],
  "overflow-flush": ["ERROR request failed: {\"headers\":{\"X-Tenant\":\""],
  "ansi-colors": ["2026-09-14T08:28:39.022673Z ERROR name=\"BatchSpanProcessor.ExporterError\"", "apiKey=[x]"],
  "ansi-split-escape": ["abcredplain"],
  "long-unterminated": ["ERROR {\"headers\":"],
  "escape-split-in-string": ["{\"x\":\"a\\\"} still string\"}"],
  "backtick-inspect": ["Error handling request {\n  text: `a } b`,\n  id: 1\n}", "next"],
  "crlf-lines": ["line one", "line two"],
  "pretty-json-chunked": ["ERROR {\n  \"a\": 1,\n  \"b\": [1, 2]\n}", "next"],
  "unicode-lines": ["¡Falló la canción! “año” 😀 e\u0301", "\u0085fin\u0085"],
  "unicode-secret": ['ERROR {"título":"[x]","año":"😀"}'],
  "unicode-within-limit": ['{"a":"ñññññ'],
};

function compare(name: string, chunks: readonly string[], limit?: number): void {
  const messages = runStream(chunks, limit);
  results.push({ name, pass: JSON.stringify(messages) === JSON.stringify(expectedMessages[name]) });
}

function chunked(text: string, size: number): string[] {
  const parts: string[] = [];
  for (let index = 0; index < text.length; index += size) parts.push(text.slice(index, index + size));
  return parts;
}

compare("two-chunk-json-secret", ['ERROR request failed: {"headers":{"X-Tenant":"', 'SECRET"}}\n']);
compare("multiline-payload", ['ERROR {"headers":\n{"X-Tenant":"SECRET"},"message":"request failed"}\nplain line\n']);
compare("undecided-wait", ["ERROR {", '\n"headers":\n{"X-Tenant":"SECRET"},"message":"request failed"}\n']);
compare("bracket-no-payload", ["the agent wrote {\nand then stopped\n"]);
compare("inspect-dump", [dump.slice(0, 30), `${dump.slice(30)}\nnext line\nError: can't {connect\n`]);
compare("complete-records-held-rest", ['first line\nsecond line\n{"apiKey":"SECRET"', "}\n"]);
compare("flush-partial", ["the agent stopped"]);
compare(
  "overflow-limit",
  ['ERROR request failed: {"headers":{"X-Tenant":"', 'SECRET"},"message":"request failed"}\nplain line\n'],
  32,
);
compare("overflow-flush", ['ERROR request failed: {"headers":{"X-Tenant":"', 'SECRET"},"message":"request'], 32);
compare("ansi-colors", [
  `${ESC}[2m2026-09-14T08:28:39.022673Z${ESC}[0m ${ESC}[31mERROR${ESC}[0m ${ESC}[3mname${ESC}[0m${ESC}[2m=${ESC}[0m"BatchSpanProcessor.ExporterError"\n`,
  `${ESC}[3mapiKey${ESC}[0m${ESC}[2m=${ESC}[0mSECRET\n`,
]);
compare("ansi-split-escape", [`abc${ESC}`, `[31mred${ESC}]0;title${String.fromCharCode(7)}plain\n`]);
compare("long-unterminated", [`ERROR {"headers":${"\n".repeat(60000)}`]);
compare("escape-split-in-string", ['{"x":"a\\', '"} still string"}\n']);
compare("backtick-inspect", chunked("Error handling request {\n  text: `a } b`,\n  id: 1\n}\nnext\n", 7));
compare("crlf-lines", chunked("line one\r\nline two\r\n", 3));
compare("pretty-json-chunked", chunked('ERROR {\n  "a": 1,\n  "b": [1, 2]\n}\nnext\n', 5));
compare("unicode-lines", ["\u00a0¡Falló la can", "ción! “año” 😀 e\u0301\ufeff\n\u00a0\u0085fin\u0085\n"]);
compare("unicode-secret", ['ERROR {"título":"SEC', 'RET","año":"😀"}\n']);
compare("unicode-within-limit", ['{"a":"', "ñññññ"], 12);

const initialState: DiagnosticPushState = {
  pending: "",
  cursor: 0,
  depth: 0,
  inString: false,
  escaped: false,
  inspect: false,
  quote: '"',
  undecided: null,
  dropping: false,
};
const direct = pushDiagnosticNative(initialState, "hello\n", 65536);
results.push({
  name: "direct-push-facade",
  pass: direct !== undefined && direct.pending === "" && direct.emitted.length === 1 && direct.emitted[0] === "hello",
});
results.push({
  name: "direct-push-unicode",
  pass: pushDiagnosticNative(initialState, "¡Falló la canción! 😀\n", 65536)?.emitted[0] === "¡Falló la canción! 😀",
});
results.push({
  name: "direct-push-invalid-cursor",
  pass: pushDiagnosticNative({ ...initialState, pending: "ab", cursor: 9 }, "x\n", 100) === undefined,
});

results.push({
  name: "shorten-and-strip-ansi",
  pass:
    shortenDiagnosticNative("abcdef", 3) === "abc" &&
    shortenDiagnosticNative("ab", 2000) === "ab" &&
    shortenDiagnosticNative("añb😀c", 3) === "añb" &&
    shortenDiagnosticNative("añb😀c", 4) === "añb" &&
    shortenDiagnosticNative("añb😀c", 5) === "añb😀" &&
    stripAnsiNative(`${ESC}[31mred${ESC}[0m plain`) === "red plain" &&
    stripAnsiNative(`${ESC}]8;;http://example.com${ESC}\\link${ESC}]8;;${ESC}\\`) === "link",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} stderr-diagnostics case(s) differ. See ${join(outDir, "report.json")}`);
}
