import { once } from "node:events";
import { mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { Effect } from "effect";

import { checkAnthropicApiKey, checkGeminiApiKey } from "../src/backend/provider-api-key-checks";
import { nativeAdapter } from "../src/backend/native-request";

const { apiKeyBaseUrlNative } = nativeAdapter("provider-api-key-checks").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "provider-api-key-checks-native-e2e");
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

const FALLBACK = "https://fallback.example.com";
const urlCases: ReadonlyArray<readonly [string, string | undefined, string | undefined, string, string]> = [
  ["variable-wins", " https://var.example.com/// ", "https://env.example.com", FALLBACK, "https://var.example.com"],
  ["blank-variable-env-wins", "   ", " https://env.example.com// ", FALLBACK, "https://env.example.com"],
  ["both-blank-fallback", "", " ", `${FALLBACK}///`, FALLBACK],
  ["both-missing-fallback", undefined, undefined, FALLBACK, FALLBACK],
  ["empty-everything", undefined, undefined, "", ""],
  ["spanish-host", "\ufeffhttps://españa.example.com/canción/\u00a0", undefined, FALLBACK, "https://españa.example.com/canción"],
  ["nbsp-variable-is-blank", "\u00a0\u3000", undefined, FALLBACK, FALLBACK],
  ["emoji-environment", undefined, "https://😀.example.com/", FALLBACK, "https://😀.example.com"],
];

for (const [name, variable, environment, fallback, expected] of urlCases) {
  record(`url:${name}`, apiKeyBaseUrlNative(variable, environment, fallback) === expected, true);
}

interface OutcomeCase {
  readonly name: string;
  readonly provider: "anthropic" | "gemini";
  readonly status: number;
  readonly expected: "pass" | "refused" | "fail";
}

const outcomeCases: OutcomeCase[] = [
  { name: "ok-pass", provider: "anthropic", status: 200, expected: "pass" },
  { name: "refused-401", provider: "anthropic", status: 401, expected: "refused" },
  { name: "refused-403", provider: "gemini", status: 403, expected: "refused" },
  { name: "anthropic-400-fail", provider: "anthropic", status: 400, expected: "fail" },
  { name: "gemini-400-refused", provider: "gemini", status: 400, expected: "refused" },
  { name: "server-error-fail", provider: "gemini", status: 500, expected: "fail" },
];

let status = 200;
const server = createServer((_request, response) => {
  response.writeHead(status).end();
}).listen(0, "127.0.0.1");
await once(server, "listening");
const address = server.address();
if (address === null || typeof address === "string") throw new Error("The key check server has no port.");
const baseUrl = `http://127.0.0.1:${address.port}/`;

for (const entry of outcomeCases) {
  status = entry.status;
  const check =
    entry.provider === "anthropic"
      ? checkAnthropicApiKey("test", { ANTHROPIC_BASE_URL: baseUrl })
      : checkGeminiApiKey("test", { GOOGLE_GEMINI_BASE_URL: baseUrl });
  const outcome = await Effect.runPromise(
    check.pipe(
      Effect.map((accepted) => (accepted ? "pass" : "refused")),
      Effect.catch(() => Effect.succeed("fail")),
    ),
  );
  record(`outcome:${entry.name}`, outcome === entry.expected, true);
}
server.close();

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
  throw new Error(`${report.failed} provider key check case(s) differ. See ${join(outDir, "report.json")}`);
}
