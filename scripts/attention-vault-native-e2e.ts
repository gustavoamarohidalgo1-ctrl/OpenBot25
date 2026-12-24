import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const attentionRegistryOps = nativeInlineAdapter("agent/attention-registry", "openbot_native_attention_registry_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "attention-vault-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const results: CaseResult[] = [];
function check(name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: JSON.stringify(native) === JSON.stringify(expected),
    nativeUsed: native !== undefined,
  });
}
check(
  "entered-login",
  parseNative(
    attentionRegistryOps.enteredVaultItemNative("login", {
      website: "  example.com ",
      username: " ann ",
      password: "secret",
    }),
  ),
  { kind: "login", id: null, website: "example.com", username: "ann", notes: "", password: "secret" },
);
check("entered-login-empty", attentionRegistryOps.enteredVaultItemNative("login", {}), "");
check(
  "entered-card",
  parseNative(
    attentionRegistryOps.enteredVaultItemNative("card", { number: "4111", expiry: "03 / 29", label: " Visa " }),
  ),
  {
    kind: "card",
    id: null,
    label: "Visa",
    nameOnCard: "",
    expMonth: 3,
    expYear: 2029,
    billingContactId: null,
    number: "4111",
    securityCode: null,
  },
);
check(
  "entered-card-bad-expiry",
  parseNative(attentionRegistryOps.enteredVaultItemNative("card", { number: "4111", expiry: "soon" })),
  {
    kind: "card",
    id: null,
    label: "",
    nameOnCard: "",
    expMonth: "NaN",
    expYear: "NaN",
    billingContactId: null,
    number: "4111",
    securityCode: null,
  },
);
check("entered-contact-empty", attentionRegistryOps.enteredVaultItemNative("contact", { label: "  " }), "");
check(
  "vault-misplaced",
  parseNative(
    attentionRegistryOps.vaultChangeNative({
      args: { kind: "login", website: "x", bogus: 1 },
      allowed: ["website", "username", "password", "twoStepKey"],
      twoStepKeyInvalid: false,
      urlOrigin: null,
      urlHttp: false,
      urlHostname: null,
      twoStepInvalidText: "bad key",
      loginAddFieldsText: "need fields",
      cardAddRefusedText: "no card",
    }),
  ),
  { error: "bogus is not a field of a login. Its fields are: website, username, password, twoStepKey." },
);
check(
  "vault-login-saved",
  parseNative(
    attentionRegistryOps.vaultChangeNative({
      args: { kind: "login", id: "L1", username: "ann", password: "pw" },
      allowed: ["website", "username", "password", "twoStepKey"],
      twoStepKeyInvalid: false,
      urlOrigin: null,
      urlHttp: false,
      urlHostname: null,
      twoStepInvalidText: "bad key",
      loginAddFieldsText: "need fields",
      cardAddRefusedText: "no card",
    }),
  ),
  { kind: "login", id: "L1", username: "ann", password: "pw", twoStepKey: null },
);
check(
  "vault-login-new",
  parseNative(
    attentionRegistryOps.vaultChangeNative({
      args: { kind: "login", website: "example.com", password: "pw", username: "ann" },
      allowed: ["website", "username", "password", "twoStepKey"],
      twoStepKeyInvalid: false,
      urlOrigin: "https://example.com",
      urlHttp: true,
      urlHostname: "example.com",
      twoStepInvalidText: "bad key",
      loginAddFieldsText: "need fields",
      cardAddRefusedText: "no card",
    }),
  ),
  { kind: "newLogin", login: { origin: "https://example.com", username: "ann", password: "pw" }, twoStepKey: null },
);
check(
  "vault-contact-empty",
  parseNative(
    attentionRegistryOps.vaultChangeNative({
      args: { kind: "contact" },
      allowed: [
        "label",
        "fullName",
        "address",
        "address2",
        "city",
        "region",
        "postalCode",
        "country",
        "phone",
        "email",
      ],
      twoStepKeyInvalid: false,
      urlOrigin: null,
      urlHttp: false,
      urlHostname: null,
      twoStepInvalidText: "bad key",
      loginAddFieldsText: "need fields",
      cardAddRefusedText: "no card",
    }),
  ),
  { error: "Give at least one contact field." },
);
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
  throw new Error(`${report.failed} attention vault case(s) differ. See ${join(outDir, "report.json")}`);
}
