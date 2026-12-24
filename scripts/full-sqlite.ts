import { existsSync } from "node:fs";
import { resolve } from "node:path";

const library = resolve(import.meta.dir, "../native/target/release/libopenbot_test_sqlite.dylib");

if (process.platform === "darwin" && existsSync(library)) {
  const { Database } = await import("bun:sqlite");
  Database.setCustomSQLite(library);
}
