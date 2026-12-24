import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import {
  ANTIGRAVITY_TOKEN_FILE,
  importAntigravityToken,
  readAntigravityEmail,
} from "../src/backend/antigravity-token-import";
import { nativeAdapter } from "../src/backend/native-request";

const {
  antigravityEmailTextNative,
  antigravityRefreshTokenNative,
  antigravityTokenFileTextNative,
} = nativeAdapter("antigravity-token").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "antigravity-token-native-e2e");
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

function refuses(work: () => unknown): boolean {
  try {
    work();
    return false;
  } catch (error) {
    return error instanceof Error && error.message === "Native operation is unavailable.";
  }
}

record("refresh:no-method", antigravityRefreshTokenNative(null, "tok-1") === "tok-1", true);
record("refresh:google-method", antigravityRefreshTokenNative("oauth-personal", "tok-1") === "tok-1", true);
record("refresh:other-method", antigravityRefreshTokenNative("other", "tok-1") === null, true);
record("refresh:empty-token", antigravityRefreshTokenNative(null, "") === null, true);
record("refresh:null-token", antigravityRefreshTokenNative(null, null) === null, true);
record("refresh:spanish", antigravityRefreshTokenNative(null, "café-token") === "café-token", true);

record("email:present", antigravityEmailTextNative("dev@example.test") === "dev@example.test", true);
record("email:padded", antigravityEmailTextNative("  dev@example.test  ") === "dev@example.test", true);
record("email:empty", antigravityEmailTextNative("") === null, true);
record("email:blank", antigravityEmailTextNative("   ") === null, true);
record("email:null", antigravityEmailTextNative(null) === null, true);
record("email:spanish", antigravityEmailTextNative("\u00a0josé@españa.test\ufeff") === "josé@españa.test", true);

record(
  "token-file:text",
  (() => {
    const text = antigravityTokenFileTextNative("tok-abc");
    if (text === undefined) return false;
    const parsed = JSON.parse(text);
    if (!isDynamicRecord(parsed)) return false;
    const token = parsed.token;
    if (!isDynamicRecord(token)) return false;
    return (
      token.access_token === "" &&
      token.token_type === "Bearer" &&
      token.refresh_token === "tok-abc" &&
      token.expiry === "2000-01-01T00:00:00Z" &&
      parsed.auth_method === "consumer" &&
      parsed.id_token_email === ""
    );
  })(),
  true,
);
record("token-file:spanish", antigravityTokenFileTextNative("café-😀").includes('"refresh_token":"café-😀"'), true);

process.env.OPENBOT_ANTIGRAVITY_TOKEN_DISABLED = "1";
record("disabled-env:refresh-refused", refuses(() => antigravityRefreshTokenNative(null, "tok-1")), false);
record("disabled-env:email-refused", refuses(() => antigravityEmailTextNative("a@b.test")), false);
delete process.env.OPENBOT_ANTIGRAVITY_TOKEN_DISABLED;

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-antigravity-token-"));
  writeFileSync(join(directory, "settings.json"), JSON.stringify({ auth: { type: "oauth-personal" } }));
  writeFileSync(join(directory, "acp_token.json"), JSON.stringify({ refresh_token: "legacy-tok" }));
  importAntigravityToken(directory);
  const tokenPath = join(directory, ANTIGRAVITY_TOKEN_FILE);
  const tokenText = existsSync(tokenPath) ? readFileSync(tokenPath, "utf8") : "";
  const marker = existsSync(join(directory, "openbot-token-imported"));
  const authState = existsSync(join(directory, "cache", "acp-auth-state.json"))
    ? readFileSync(join(directory, "cache", "acp-auth-state.json"), "utf8")
    : "";
  record(
    "wired:legacy-import-writes-token",
    tokenText.includes('"refresh_token":"legacy-tok"') && marker && authState.includes("oauth-personal"),
    true,
  );
  writeFileSync(tokenPath, '{"id_token_email":"  josé@example.test  "}');
  importAntigravityToken(directory);
  const email = await Effect.runPromise(readAntigravityEmail(tokenPath));
  record(
    "wired:second-import-noop-email-trimmed",
    readFileSync(tokenPath, "utf8").includes("josé@example.test") && email === "josé@example.test",
    true,
  );
}

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-antigravity-token-other-"));
  writeFileSync(join(directory, "settings.json"), JSON.stringify({ auth: { type: "other-method" } }));
  writeFileSync(join(directory, "acp_token.json"), JSON.stringify({ refresh_token: "legacy-tok" }));
  importAntigravityToken(directory);
  record("wired:other-method-no-import", !existsSync(join(directory, ANTIGRAVITY_TOKEN_FILE)), true);
}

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
  throw new Error(`${report.failed} antigravity token case(s) differ. See ${join(outDir, "report.json")}`);
}
