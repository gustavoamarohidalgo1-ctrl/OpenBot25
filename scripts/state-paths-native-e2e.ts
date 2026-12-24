import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const seatbelt = nativeInlineAdapter("seatbelt-profile", "openbot_native_seatbelt_profile_v1");
const seatbeltNative = (op: string, input: object) => seatbelt.select("record", { op, ...input });

const outDir = join(import.meta.dir, "..", ".openbot-build", "state-paths-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

const results: CaseResult[] = [];
function check(name: string, pass: boolean, native: unknown): void {
  results.push({ name, pass, nativeUsed: native !== undefined });
}
const antigravity = seatbeltNative("antigravityStatePaths", { geminiHome: "/home/u/.gemini" });
check(
  "antigravity",
  isDynamicRecord(antigravity) &&
    Array.isArray(antigravity.writable) &&
    antigravity.writable[0] === "/home/u/.gemini/antigravity-acp",
  antigravity,
);
const cursor = seatbeltNative("cursorStatePaths", { input: {
    userConfig: "/cfg/cursor",
    dataHome: "/data",
    fixedHome: "/home/u/.cursor",
    confinedConfig: "/confined",
    confinedCache: "/cache",
    keychainFiles: ["/lock1"],
  } });
check(
  "cursor",
  isDynamicRecord(cursor) &&
    Array.isArray(cursor.protected) &&
    cursor.protected.includes("/cfg/cursor/cli-config.json") &&
    isDynamicRecord(cursor.protectedInProjects),
  cursor,
);
const mistral = seatbeltNative("mistralStatePaths", { vibeHome: "/home/u/.vibe", keychainFiles: ["/lock2"] });
check(
  "mistral",
  isDynamicRecord(mistral) &&
    Array.isArray(mistral.protected) &&
    mistral.protected.includes("/home/u/.vibe/config.toml"),
  mistral,
);
const copilot = seatbeltNative("copilotStatePaths", { input: { copilotHome: "/home/u/.copilot", confinedCache: "/ccache", keychainFiles: [] } });
check(
  "copilot",
  isDynamicRecord(copilot) &&
    Array.isArray(copilot.writable) &&
    copilot.writable[0] === "/home/u/.copilot" &&
    copilot.writable[1] === "/ccache",
  copilot,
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
  throw new Error(`${report.failed} state paths case(s) differ. See ${join(outDir, "report.json")}`);
}
