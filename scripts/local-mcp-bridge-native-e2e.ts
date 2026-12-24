import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { nativeInlineAdapter } from "../src/backend/native-request";

const { listedToolsPicksNative, rpcMethodsClassifyNative, describeExchangeNative, exchangeSkeletonNative } =
  nativeInlineAdapter("local-mcp-bridge", "openbot_native_local_mcp_bridge_v1").required;

const OUT = resolve(import.meta.dirname, "../.openbot-build/local-mcp-bridge-native-e2e");

function libraryFile():
  | "openbot_local_mcp_bridge.dll"
  | "libopenbot_local_mcp_bridge.dylib"
  | "libopenbot_local_mcp_bridge.so" {
  if (process.platform === "win32") return "openbot_local_mcp_bridge.dll";
  if (process.platform === "darwin") return "libopenbot_local_mcp_bridge.dylib";
  return "libopenbot_local_mcp_bridge.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  let pass = true;
  try {
    run();
  } catch {
    pass = false;
  }
  results.push({ name, pass });
}

function directChecks(): void {
  check("listed-tools-picks", () => {
    assert.deepStrictEqual(
      listedToolsPicksNative([
        ["a", "b"],
        ["b", "c"],
      ]),
      [
        [0, 0],
        [0, 1],
        [1, 1],
      ],
    );
    assert.deepStrictEqual(listedToolsPicksNative([[]]), []);
  });
  check("rpc-methods", () => {
    assert.deepStrictEqual(
      rpcMethodsClassifyNative([
        { hasMethod: true, method: "tools/call" },
        { hasMethod: true, method: "Bad Method!" },
        { hasMethod: false, method: null },
        { hasMethod: true, method: "a".repeat(65) },
      ]),
      ["tools/call", "other", "response", "other"],
    );
  });
  check("describe-exchange", () => {
    assert.strictEqual(
      describeExchangeNative({
        at: 1500,
        from: 1000,
        httpMethod: "POST",
        methods: ["tools/call", "ping"],
        closedAt: 1800,
        status: 200,
        current: true,
      }),
      "500ms POST tools/call,ping 200 in 300ms",
    );
    assert.strictEqual(
      describeExchangeNative({
        at: 1500,
        from: 1000,
        httpMethod: "GET",
        methods: [],
        closedAt: null,
        status: null,
        current: false,
      }),
      "500ms GET - open old-token",
    );
  });
  check("exchange-skeleton", () => {
    assert.deepStrictEqual(exchangeSkeletonNative({ at: 42, httpMethod: "POST", current: true }), {
      at: 42,
      httpMethod: "POST",
      rpcMethods: [],
      current: true,
      status: null,
      closedAt: null,
    });
  });
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_LOCAL_MCP_BRIDGE_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `local mcp bridge library not found at ${libraryPath}`);

  directChecks();

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
