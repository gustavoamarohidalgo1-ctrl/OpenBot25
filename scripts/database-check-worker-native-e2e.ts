import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { chmodSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { Effect } from "effect";
import {
  checkDatabaseIntegrityInWorker,
  isDamagedDatabaseCode,
  redactDatabasePath,
} from "../src/backend/database/database-check-worker";

const replyFolder = mkdtempSync(join(tmpdir(), "openbot-database-check-worker-"));

async function checked(reply: object): Promise<unknown> {
  const program = join(replyFolder, "reply.sh");
  writeFileSync(program, `#!/bin/sh\nprintf '%s' '${JSON.stringify(reply)}'\n`);
  chmodSync(program, 0o755);
  process.env.OPENBOT_DB_CHECK_PATH = program;
  try {
    return await Effect.runPromise(checkDatabaseIntegrityInWorker("/data/openbot.db"));
  } finally {
    delete process.env.OPENBOT_DB_CHECK_PATH;
  }
}

const outDir = join(import.meta.dir, "..", ".openbot-build", "database-check-worker-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Case {
  readonly name: string;
  readonly run: () => unknown;
  readonly expected: unknown;
}

const cases: readonly Case[] = [
  {
    name: "problems",
    run: () => checked({ problems: ["ok"] }),
    expected: ["ok"],
  },
  {
    name: "damaged-code",
    run: () => checked({ failure: "bad /data/openbot.db here", code: 11 }),
    expected: ["bad openbot.db here"],
  },
  {
    name: "damaged-masked-code",
    run: () => checked({ failure: "disk error", code: 267 }),
    expected: ["disk error"],
  },
  {
    name: "other-code",
    run: () => checked({ failure: "nope", code: 5 }),
    expected: null,
  },
  {
    name: "redact-path-twice",
    run: () => redactDatabasePath("bad /data/openbot.db and /data/openbot.db", "/data/openbot.db"),
    expected: "bad openbot.db and openbot.db",
  },
  {
    name: "redact-path-absent",
    run: () => redactDatabasePath("no path here", "/data/openbot.db"),
    expected: "no path here",
  },
  {
    name: "damaged-masked",
    run: () => isDamagedDatabaseCode(267),
    expected: true,
  },
  {
    name: "damaged-not-a-database",
    run: () => isDamagedDatabaseCode(26),
    expected: true,
  },
  {
    name: "damaged-other",
    run: () => isDamagedDatabaseCode(5),
    expected: false,
  },
  {
    name: "damaged-missing-code",
    run: () => isDamagedDatabaseCode(undefined),
    expected: false,
  },
];

const results: { name: string; pass: boolean; actual: unknown }[] = [];
for (const { name, run, expected } of cases) {
  const actual = await run();
  results.push({ name, pass: isDeepStrictEqual(actual, expected), actual });
}

const failed = results.filter((entry) => !entry.pass);
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: results.length, failed: failed.length, cases: results }, null, 2));
process.stdout.write(`${JSON.stringify({ total: results.length, failed: failed.length })}\n`);
if (failed.length > 0) throw new Error(`Cases failed: ${failed.map((entry) => entry.name).join(", ")}`);
