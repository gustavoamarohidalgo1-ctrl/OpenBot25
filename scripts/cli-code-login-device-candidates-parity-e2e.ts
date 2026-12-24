import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const cliCodeLogin = nativeInlineAdapter("agent/cli-code-login", "openbot_native_cli_code_login_v1");
const devicePromptCandidatesNative = (text: string) =>
  cliCodeLogin.select("array", { op: "devicePromptCandidates", text }, "candidates");

const outDir = join(import.meta.dir, "..", ".openbot-build", "cli-code-login-device-candidates-parity-e2e");
mkdirSync(outDir, { recursive: true });

interface Candidate {
  userCode: string;
  userCodeValid: boolean;
  https: boolean;
  baseHref: string;
  href: string;
  hasSearch: boolean;
}

function oracle(text: string): Candidate[] {
  return text
    .split("\n")
    .slice(0, -1)
    .flatMap((line) => {
      let event: unknown;
      try {
        event = JSON.parse(line.trim());
      } catch {
        return [];
      }
      if (!isDynamicRecord(event)) return [];
      if (event.type !== "verification_url") return [];
      const data = event.data;
      if (!isDynamicRecord(data)) return [];
      const url = data.verification_url;
      const userCode = data.user_code;
      if (typeof url !== "string" || typeof userCode !== "string") return [];
      const parseable = URL.canParse(url);
      let baseHref = "";
      let hasSearch = false;
      let https = false;
      if (parseable) {
        const page = new URL(url);
        https = page.protocol === "https:";
        hasSearch = page.search !== "";
        const base = new URL(page.href);
        base.search = "";
        baseHref = base.href;
      }
      return [
        {
          userCode,
          userCodeValid: /^[A-Za-z0-9]{3,12}(?:-[A-Za-z0-9]{3,12})*$/.test(userCode),
          https,
          baseHref,
          href: parseable ? new URL(url).href : url,
          hasSearch,
        },
      ];
    });
}

function line(url: string, code: string): string {
  return JSON.stringify({ type: "verification_url", data: { verification_url: url, user_code: code } });
}

const cases: { name: string; text: string }[] = [
  {
    name: "basic-https-query",
    text: `${line("https://login.example.com/device?code=abc&next=1", "ABCD-1234")}\npartial`,
  },
  {
    name: "http-and-default-port",
    text: `${line("http://EXAMPLE.com:80/login", "CODE1")}\n${line("https://example.com:443/login#frag", "CODE2")}\nx`,
  },
  {
    name: "relative-and-invalid",
    text: `${line("/relative/path", "CODE3")}\nnot json\n${line("https://ok.example.com", "TOOLONGCODE12345")}\nx`,
  },
  {
    name: "dot-segments-and-spaces",
    text: `${line("https://example.com/a/./b/../c d?x=y z", "CODE4")}\nx`,
  },
  {
    name: "empty-query-and-fragment",
    text: `${line("https://example.com/path?", "CODE5")}\n${line("https://example.com/path#", "CODE6")}\nx`,
  },
  {
    name: "wrong-type-and-missing",
    text: `${JSON.stringify({ type: "other", data: { verification_url: "https://x.example.com", user_code: "CODE7" } })}\n${JSON.stringify({ type: "verification_url", data: { verification_url: "https://x.example.com" } })}\nx`,
  },
  {
    name: "last-line-excluded",
    text: `${line("https://first.example.com", "FIRST1")}\n${line("https://second.example.com", "SECOND")}`,
  },
];

const results = cases.map((entry) => {
  const expected = oracle(entry.text);
  const native = devicePromptCandidatesNative(entry.text);
  const pass = native !== undefined && JSON.stringify(native) === JSON.stringify(expected);
  return { name: entry.name, pass, nativeUsed: native !== undefined };
});
const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
process.exit(failed.length > 0 ? 1 : 0);
