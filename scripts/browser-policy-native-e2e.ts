import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { INPUT_LIMITS } from "@openbot/contracts/input-limits";
import { nativeInlineAdapter } from "../src/backend/native-request";

const browserPolicyOps = nativeInlineAdapter("browser-policy","openbot_native_browser_policy_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-policy-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function urlHeadOracle(input: string): { error: string | null; withProtocol: string } {
  const value = input.trim();
  if (!value) return { error: "required", withProtocol: "" };
  if (value.length > INPUT_LIMITS.browserUrl) return { error: "tooLong", withProtocol: "" };
  const withProtocol = /^[a-z][a-z0-9+.-]*:/i.test(value) ? value : `https://${value}`;
  return { error: null, withProtocol };
}

const urlCases: readonly string[] = [
  "",
  "   ",
  "example.com",
  "http://a.b/c",
  "HTTPS://a.b",
  "ftp://a.b",
  "a:b",
  "1http://x",
  "x".repeat(INPUT_LIMITS.browserUrl + 1),
  "x".repeat(INPUT_LIMITS.browserUrl),
  "a+b-c.d:e",
  "://missing-scheme",
  "with space.com",
];
for (const [index, input] of urlCases.entries()) {
  const native = browserPolicyOps.urlHeadNative(input.trim(), INPUT_LIMITS.browserUrl);
  results.push({
    name: `url-head-${index}`,
    pass: native !== undefined && JSON.stringify(native) === JSON.stringify(urlHeadOracle(input)),
  });
}

function languageOracle(codes: readonly string[]): string {
  const base = (code: string) => code.split("-")[0] ?? code;
  const expanded: string[] = [];
  for (const [index, code] of codes.entries()) {
    if (!expanded.includes(code)) expanded.push(code);
    const next = codes[index + 1];
    if (code.includes("-") && (next === undefined || base(next) !== base(code)) && !expanded.includes(base(code)))
      expanded.push(base(code));
  }
  return expanded.join(",");
}

const languageCases: Array<{ readonly codes: readonly string[] }> = [
  { codes: ["en-US"] },
  { codes: ["en"] },
  { codes: ["en-US", "fr-FR"] },
  { codes: ["en-US", "en-GB"] },
  { codes: ["fr", "en-US", "fr-CA"] },
  { codes: [] },
  { codes: ["zh-Hans-CN", "zh-TW"] },
  { codes: ["en-US", "en-US"] },
];
for (const [index, entry] of languageCases.entries()) {
  const native = browserPolicyOps.languageCodesNative(entry.codes);
  results.push({
    name: `language-codes-${index}`,
    pass: native !== undefined && native === languageOracle(entry.codes),
  });
}

function linuxOracle(input: {
  readonly languages: readonly string[];
  readonly valid: readonly string[];
  readonly localeValid: readonly string[];
}): string | null {
  if (input.valid.length === input.languages.length) return null;
  const [locale = "en-US"] = input.localeValid;
  return (input.valid.length > 0 ? input.valid : [locale]).map((tag) => tag.replaceAll("-", "_")).join(":");
}

const linuxCases: Array<{
  readonly languages: readonly string[];
  readonly valid: readonly string[];
  readonly localeValid: readonly string[];
}> = [
  { languages: ["en-US"], valid: ["en-US"], localeValid: ["en-US"] },
  { languages: ["en-US", "bad!"], valid: ["en-US"], localeValid: ["en-US"] },
  { languages: ["bad!"], valid: [], localeValid: ["fr-FR"] },
  { languages: ["bad!"], valid: [], localeValid: [] },
  { languages: [], valid: [], localeValid: [] },
];
for (const [index, entry] of linuxCases.entries()) {
  const native = browserPolicyOps.linuxLanguagesNative(entry);
  results.push({
    name: `linux-languages-${index}`,
    pass: native !== undefined && native === linuxOracle(entry),
  });
}

const fragmentCases: readonly string[] = ["https://a.b/c#frag", "https://a.b/c", "#top", "", "a#b#c"];
for (const [index, url] of fragmentCases.entries()) {
  const native = browserPolicyOps.withoutFragmentNative(url);
  const fragment = url.indexOf("#");
  const expected = fragment === -1 ? url : url.slice(0, fragment);
  results.push({
    name: `without-fragment-${index}`,
    pass: native !== undefined && native === expected,
  });
}

const permissionCases: readonly string[] = ["clipboard-sanitized-write", "storage-access", "geolocation", ""];
for (const [index, permission] of permissionCases.entries()) {
  const native = browserPolicyOps.permissionAllowedNative(permission);
  results.push({
    name: `permission-${index}`,
    pass:
      native !== undefined &&
      native === (permission === "clipboard-sanitized-write" || permission === "storage-access"),
  });
}

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} browser-policy case(s) differ. See ${join(outDir, "report.json")}`);
}
