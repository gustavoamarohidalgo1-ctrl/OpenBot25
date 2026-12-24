import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { isHttpsUrl, stripMetaApiKey } from "../src/backend/agent/muse-login";

const outDir = join(import.meta.dir, "..", ".openbot-build", "muse-login-native-e2e");
mkdirSync(outDir, { recursive: true });

const kept = { PATH: "/bin", HOME: "/Users/josé/😀", SALUDO: "“¿Qué tal?”\u00a0" };
const environment = { ...kept, meta_api_key: "secret", META_API_KEY: "secret2" };
stripMetaApiKey(environment);
const cases = [
  { name: "strip-meta", actual: environment, expected: kept },
  { name: "https-valid", actual: isHttpsUrl("https://example.com"), expected: true },
  { name: "https-spanish", actual: isHttpsUrl("https://españa.example/canción"), expected: true },
  { name: "https-http", actual: isHttpsUrl("http://example.com"), expected: false },
  { name: "https-garbage", actual: isHttpsUrl("not a url"), expected: false },
];

const results = cases.map(({ name, actual, expected }) => ({ name, pass: isDeepStrictEqual(actual, expected) }));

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
  throw new Error(`${report.failed} muse-login-native-e2e case(s) differ. See ${join(outDir, "report.json")}`);
}
