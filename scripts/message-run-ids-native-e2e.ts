import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { runIdOrigins } from "../src/backend/message-run-ids";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { runIdOriginsNative } = nativeInlineAdapter("message-run-ids", "openbot_native_message_run_ids_v1", ).api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "message-run-ids-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

const originCases: ReadonlyArray<readonly [string, readonly string[]]> = [
  [
    "0123abcd",
    [
      "0123abcd",
      "0123abcc",
      "0123abcf",
      "0123abce",
      "0123abc9",
      "0123abc8",
      "0123abcb",
      "0123abca",
      "0123abc5",
      "0123abc4",
      "0123abc7",
      "0123abc6",
      "0123abc1",
      "0123abc0",
      "0123abc3",
      "0123abc2",
      "0123abdd"
    ]
  ],
  [
    "ABCDEF12",
    [
      "ABCDEF12",
      "abcdef13",
      "abcdef10",
      "abcdef11",
      "abcdef16",
      "abcdef17",
      "abcdef14",
      "abcdef15",
      "abcdef1a",
      "abcdef1b",
      "abcdef18",
      "abcdef19",
      "abcdef1e",
      "abcdef1f",
      "abcdef1c",
      "abcdef1d",
      "abcdef02"
    ]
  ],
  [
    "short",
    [
      "short"
    ]
  ],
  [
    "0123abcg",
    [
      "0123abcg"
    ]
  ],
  [
    "0123abcd-extra",
    [
      "0123abcd-extra"
    ]
  ],
  [
    "  1234567",
    [
      "  1234567"
    ]
  ],
  [
    "",
    [
      ""
    ]
  ],
  [
    "12345678",
    [
      "12345678",
      "12345679",
      "1234567a",
      "1234567b",
      "1234567c",
      "1234567d",
      "1234567e",
      "1234567f",
      "12345670",
      "12345671",
      "12345672",
      "12345673",
      "12345674",
      "12345675",
      "12345676",
      "12345677",
      "12345668"
    ]
  ],
  [
    "prefixffffffff",
    [
      "prefixffffffff",
      "prefixfffffffe",
      "prefixfffffffd",
      "prefixfffffffc",
      "prefixfffffffb",
      "prefixfffffffa",
      "prefixfffffff9",
      "prefixfffffff8",
      "prefixfffffff7",
      "prefixfffffff6",
      "prefixfffffff5",
      "prefixfffffff4",
      "prefixfffffff3",
      "prefixfffffff2",
      "prefixfffffff1",
      "prefixfffffff0",
      "prefixffffffef"
    ]
  ]
];
for (const [index, [id, expected]] of originCases.entries()) {
  results.push({ name: `origins-${index}`, pass: JSON.stringify(runIdOrigins(id)) === JSON.stringify(expected) });
}

results.push({
  name: "direct-origins",
  pass:
    runIdOriginsNative("0123abcd")?.length === 17 &&
    runIdOriginsNative("0123abcd")?.[0] === "0123abcd" &&
    runIdOriginsNative("0123abcd")?.[1] === "0123abcc" &&
    JSON.stringify(runIdOriginsNative("short")) === '["short"]',
});

results.push({
  name: "spanish-id",
  pass:
    JSON.stringify(runIdOrigins("canción-😀ñ")) === '["canción-😀ñ"]' && runIdOrigins("ñ😀0123abcd")[1] === "ñ😀0123abcc",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} message-run-ids case(s) differ. See ${join(outDir, "report.json")}`);
}
