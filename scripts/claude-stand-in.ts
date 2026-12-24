import { chmod, mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { ClaudeCliInfo } from "../src/backend/cli";

const SCRIPT = resolve(import.meta.dirname, "claude-stand-in-cli.ts");
const SIGNED_IN = { status: { loggedIn: true, authMethod: "claude.ai", email: "ana@example.test" } };
const quoted = (text: string) => `'${text.replaceAll("'", "'\\''")}'`;

export const setClaudeStandIn = (home: string, setup: DynamicRecord) =>
  writeFile(join(home, "cli.json"), JSON.stringify(setup));

export async function installClaudeStandIn(
  home: string,
  setup: { cli?: DynamicRecord | undefined; auth?: DynamicRecord | undefined } = {},
): Promise<ClaudeCliInfo> {
  await mkdir(home, { recursive: true });
  const executable = join(home, "claude");
  const command = [process.execPath, "--no-install", SCRIPT].map(quoted).join(" ");
  await writeFile(executable, `#!/bin/sh\nCLAUDE_STAND_IN_HOME=${quoted(home)} exec ${command} "$@"\n`);
  await chmod(executable, 0o755);
  await setClaudeStandIn(home, setup.cli ?? {});
  await writeFile(join(home, "auth.json"), JSON.stringify(setup.auth ?? SIGNED_IN));
  return { executable, version: "2.1.332", source: "system" };
}
