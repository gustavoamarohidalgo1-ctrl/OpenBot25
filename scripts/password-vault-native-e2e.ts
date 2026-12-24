import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { VaultStatus } from "@openbot/contracts/ipc";
import { type VaultWebsite, websiteMatchesOrigin } from "../src/backend/password-vault";
import { vaultClosedText } from "../src/backend/vault-items";

const outDir = join(import.meta.dir, "..", ".openbot-build", "password-vault-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function site(url: string, autofill: VaultWebsite["autofill"]): VaultWebsite {
  return { url, autofill };
}

const cases: Array<{ readonly url: string; readonly autofill: VaultWebsite["autofill"]; readonly origin: string; readonly matches: boolean }> = [
  { url: "https://example.com", autofill: "never", origin: "https://example.com", matches: false },
  { url: "http://example.com", autofill: "anywhere", origin: "http://example.com", matches: true },
  { url: "http://example.com:8081", autofill: "anywhere", origin: "http://example.com:8080", matches: false },
  { url: "https://example.com", autofill: "anywhere", origin: "http://example.com", matches: false },
  { url: "http://example.com:8081", autofill: "anywhere", origin: "https://example.com:8443", matches: true },
  { url: "http://example.com", autofill: "anywhere", origin: "https://sub.example.com", matches: false },
  { url: "https://example.com", autofill: "exact", origin: "https://example.com", matches: true },
  { url: "https://example.com:8443", autofill: "exact", origin: "https://example.com", matches: false },
  { url: "https://example.com", autofill: "exact", origin: "https://sub.example.com", matches: false },
  { url: "https://example.com:8443", autofill: "anywhere", origin: "https://example.com", matches: true },
  { url: "https://example.com", autofill: "anywhere", origin: "https://sub.example.com", matches: true },
  { url: "https://other.com", autofill: "anywhere", origin: "https://sub.example.com", matches: false },
  { url: "https://localhost:3000", autofill: "anywhere", origin: "https://localhost:4000", matches: true },
  { url: "ftp://example.com", autofill: "anywhere", origin: "https://example.com", matches: false },
  { url: "https://example.com", autofill: "anywhere", origin: "ftp://example.com", matches: false },
  { url: "https://example.com", autofill: "anywhere", origin: "not a url ::", matches: false },
  { url: "::bad", autofill: "anywhere", origin: "https://example.com", matches: false },
  { url: "example.com/path", autofill: "anywhere", origin: "https://example.com", matches: true },
  { url: "https://example.co.uk", autofill: "anywhere", origin: "https://sub.example.co.uk", matches: true },
  { url: "https://other.co.uk", autofill: "anywhere", origin: "https://sub.example.co.uk", matches: false },
];

for (const [index, entry] of cases.entries()) {
  const matches = websiteMatchesOrigin(site(entry.url, entry.autofill), entry.origin);
  results.push({ name: `match-${index}`, pass: matches === entry.matches });
}

const closedTexts = new Map<VaultStatus | undefined, string>([
  [undefined, "No Vault is available on this computer. Ask the user."],
  ["ready", "No Vault is available on this computer. Ask the user."],
  [
    "unavailable",
    "The Vault is closed, because the secret storage of this computer did not answer. Tell the user to open Server settings > Vault, which shows what to do.",
  ],
  [
    "unreadable",
    "The Vault is closed, because OpenBot cannot decrypt the Vault file on this computer. Tell the user to open Server settings > Vault, which shows what to do. Only the user decides to reset the Vault, because a reset deletes all its items.",
  ],
]);
for (const [status, text] of closedTexts) {
  results.push({ name: `closed-text-${status ?? "undefined"}`, pass: vaultClosedText(status) === text });
}

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} password-vault case(s) differ. See ${join(outDir, "report.json")}`);
}
