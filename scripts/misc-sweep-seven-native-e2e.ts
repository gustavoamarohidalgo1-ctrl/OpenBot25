import { nativeAdapter } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { operations as browserHostOps } from "../src/backend/browser-host-native";
import { operations as mailboxStoreOps } from "../src/backend/mailbox-store-native";
import { nativeDocument, nativeStringFilter } from "../src/backend/native-request";

const schemaFilter = nativeStringFilter("openbot_native_database_schema_v1");
const databaseSchema = (request: object) =>
  nativeDocument<{ value: unknown }>("object", schemaFilter(JSON.stringify(request)))?.value;

const hostNative = nativeAdapter("browser-host");
const urlCarriesSecretNative = (fields: object) =>
  hostNative.select("boolean", { op: "urlCarriesSecret", ...fields });

const outDir = join(import.meta.dir, "..", ".openbot-build", "misc-sweep-seven-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function parsed(text: string | null | undefined): object | string | null | undefined {
  if (text === undefined || text === null) return text;
  return JSON.parse(text);
}

function push(results: CaseResult[], name: string, native: unknown, expected: unknown): void {
  results.push({
    name,
    pass: native !== undefined && same(native, expected),
    nativeUsed: native !== undefined,
  });
}

const results: CaseResult[] = [];

push(
  results,
  "reaction-params",
  parsed(
    mailboxStoreOps.reactionParamsNative(
      { agentId: "a1", messageId: "m1", emoji: "👍", updatedAt: "2026-01-01", actor: { kind: "agent", agentId: "a2" } },
      4,
    ),
  ),
  ["a1", "m1", "agent", "a2", "👍", "2026-01-01", 4],
);
push(
  results,
  "append-decision-shrink",
  parsed(
    mailboxStoreOps.appendDecisionNative({
      messagesLength: 1,
      deliveriesLength: 2,
      structureMessagesLength: 2,
      structureDeliveriesLength: 2,
      addedMessageIds: [],
      addedDeliveryMessageIds: [],
    }),
  ),
  { append: false, addedDeliveryIndexes: [] },
);
push(
  results,
  "append-decision-ok",
  parsed(
    mailboxStoreOps.appendDecisionNative({
      messagesLength: 3,
      deliveriesLength: 3,
      structureMessagesLength: 2,
      structureDeliveriesLength: 2,
      addedMessageIds: ["m3"],
      addedDeliveryMessageIds: ["m3"],
    }),
  ),
  { append: true, addedDeliveryIndexes: [0] },
);
push(
  results,
  "append-decision-foreign",
  parsed(
    mailboxStoreOps.appendDecisionNative({
      messagesLength: 3,
      deliveriesLength: 3,
      structureMessagesLength: 2,
      structureDeliveriesLength: 2,
      addedMessageIds: ["m3"],
      addedDeliveryMessageIds: ["other"],
    }),
  ),
  { append: false, addedDeliveryIndexes: [] },
);

push(results, "applied-versions", databaseSchema({ op: "readAppliedVersions", hasTable: true, versions: [8, 9, 10] }), [8, 9, 10]);
push(results, "applied-versions-none", databaseSchema({ op: "readAppliedVersions", hasTable: false, versions: [] }), []);
push(
  results,
  "applied-versions-bad",
  databaseSchema({ op: "readAppliedVersions", hasTable: true, versions: [8, "nine"] }),
  "error:OpenBot database contains an invalid schema migration version.",
);

push(
  results,
  "url-carries-secret",
  urlCarriesSecretNative({
    url: "https://example.com/?token=abc12345",
    secret: "abc12345",
    decodedUrl: null,
    paramValues: ["abc12345"],
  }),
  true,
);
push(
  results,
  "url-carries-secret-decoded",
  urlCarriesSecretNative({
    url: "https://example.com/?q=hello%20world",
    secret: "hello world",
    decodedUrl: "https://example.com/?q=hello world",
    paramValues: ["hello world"],
  }),
  true,
);
push(
  results,
  "url-value-is",
  browserHostOps.urlValueIsNative({ canParse: true, secret: "abc", values: ["x", "abc"] }),
  true,
);
push(
  results,
  "url-value-is-unparseable",
  browserHostOps.urlValueIsNative({ canParse: false, secret: "abc", values: ["abc"] }),
  false,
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
  throw new Error(`${report.failed} misc sweep seven case(s) differ. See ${join(outDir, "report.json")}`);
}
