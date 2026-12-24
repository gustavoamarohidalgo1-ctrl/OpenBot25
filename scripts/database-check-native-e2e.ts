import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { Effect } from "effect";

const root = resolve(import.meta.dir, "..");
const artifactDir = join(root, ".openbot-build", "database-check-native-e2e");
const binary = join(
  root,
  "native",
  "target",
  "release",
  process.platform === "win32" ? "openbot-db-check.exe" : "openbot-db-check",
);
const validPath = join(artifactDir, "valid.db");
const corruptPath = join(artifactDir, "corrupt.db");
const garbagePath = join(artifactDir, "garbage.db");

type Classification = "clean" | "damaged" | "unavailable";

function classify(result: readonly unknown[] | null): Classification {
  if (result === null) return "unavailable";
  return result.length === 1 && result[0] === "ok" ? "clean" : "damaged";
}

async function check(path: string): Promise<Classification> {
  process.env.OPENBOT_DB_CHECK_PATH = binary;
  const { checkDatabaseIntegrityInWorker } = await import("../src/backend/database/database-check-worker");
  return classify(await Effect.runPromise(checkDatabaseIntegrityInWorker(path)));
}

function makeDatabase(): void {
  for (const path of [validPath, corruptPath, garbagePath]) {
    rmSync(path, { force: true });
    rmSync(`${path}-wal`, { force: true });
    rmSync(`${path}-shm`, { force: true });
  }
  const database = new DatabaseSync(validPath);
  database.exec("CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT NOT NULL, body TEXT NOT NULL)");
  const insert = database.prepare("INSERT INTO items (label, body) VALUES (?, ?)");
  for (let index = 0; index < 400; index += 1) {
    insert.run(`item-${index}`, `body-${index}-${"x".repeat(200)}`);
  }
  database.close();
}

function makeCorrupt(): void {
  copyFileSync(validPath, corruptPath);
  const bytes = readFileSync(corruptPath);
  for (let index = 100; index < bytes.length; index += 1) bytes[index] = 0xff;
  writeFileSync(corruptPath, bytes);
}

async function main(): Promise<void> {
  mkdirSync(artifactDir, { recursive: true });
  if (!existsBinary()) {
    const built = spawnSync(
      "cargo",
      ["build", "--release", "--manifest-path", join(root, "native", "Cargo.toml"), "-p", "openbot-db-check"],
      { stdio: "inherit" },
    );
    if (built.status !== 0) throw new Error("The database check binary did not build.");
  }
  makeDatabase();
  makeCorrupt();
  writeFileSync(garbagePath, "this is not a database\n");
  const cases = [
    { name: "valid", path: validPath, expected: "clean" },
    { name: "corrupt", path: corruptPath, expected: "damaged" },
    { name: "garbage", path: garbagePath, expected: "damaged" },
  ] as const;
  const results = [];
  let passed = true;
  for (const testCase of cases) {
    const native = await check(testCase.path);
    const casePassed = native === testCase.expected;
    passed &&= casePassed;
    results.push({ name: testCase.name, expected: testCase.expected, native, passed: casePassed });
  }
  const report = { passed, binary, results };
  writeFileSync(join(artifactDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  if (!passed) process.exitCode = 1;
}

function existsBinary(): boolean {
  try {
    readFileSync(binary, { encoding: null, flag: "r" });
    return true;
  } catch {
    return false;
  }
}

await main();
