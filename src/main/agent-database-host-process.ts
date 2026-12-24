import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { createOpenBotLogger, toLogValue } from "@openbot/logging";
import { Effect } from "effect";
import { utilityProcess } from "electron";
import {
  AGENT_DATABASE_LIMITS,
  type AgentDatabaseHostMessage,
  type AgentDatabaseHostProcess,
} from "../backend/agent-data/agent-database-protocol";
import { checkDatabaseIntegrityInWorker, isDamagedDatabaseCode } from "../backend/database/database-check-worker";

const logger = createOpenBotLogger("database-check");
const hostLogger = createOpenBotLogger("agent-database-host");

const OUTPUT_TAIL_CHARS = 1_900;

function nativeHostPath(): string | null {
  const name = process.platform === "win32" ? "openbot-agent-data.exe" : "openbot-agent-data";
  const candidates: string[] = [];
  const configured = process.env.OPENBOT_AGENT_DATABASE_PATH;
  if (configured) candidates.push(configured);
  const resources: string | undefined = process.resourcesPath;
  if (resources) candidates.push(resolve(resources, "native", `${process.platform}-${process.arch}`, name));
  try {
    candidates.push(resolve(__dirname, "../../native/target/release", name));
  } catch {}
  return candidates.find((candidate) => existsSync(candidate)) ?? null;
}

function isHostMessage(value: unknown): value is AgentDatabaseHostMessage {
  if (!isDynamicRecord(value)) return false;
  return value.kind === "ready" || (typeof value.id === "number" && typeof value.ok === "boolean");
}

function spawnNativeHost(binary: string): AgentDatabaseHostProcess {
  const child = spawn(binary, [], { stdio: ["pipe", "pipe", "pipe"] });
  let output = "";
  child.stderr?.setEncoding("utf8");
  child.stderr?.on("data", (chunk: string) => {
    output = (output + chunk).slice(-OUTPUT_TAIL_CHARS);
  });
  const listeners: ((message: AgentDatabaseHostMessage) => void)[] = [];
  if (child.stdout) {
    createInterface({ input: child.stdout }).on("line", (line) => {
      let parsed: unknown;
      try {
        parsed = JSON.parse(line);
      } catch {
        return;
      }
      if (!isHostMessage(parsed)) return;
      for (const listener of listeners) listener(parsed);
    });
  }
  return {
    send: (request) => {
      child.stdin?.write(`${JSON.stringify(request)}\n`);
    },
    onMessage: (listener) => {
      listeners.push(listener);
    },
    onExit: (listener) => {
      child.once("exit", (code) => listener(code));
    },
    recentOutput: () => output.trim(),
    kill: () => {
      child.kill();
    },
  };
}

export function spawnAgentDatabaseHost(): AgentDatabaseHostProcess {
  const native = nativeHostPath();
  if (native) {
    hostLogger.info("Starting the Rust agent data host.", native);
    return spawnNativeHost(native);
  }
  hostLogger.info("Starting the JavaScript agent data host.");
  const child = utilityProcess.fork(join(__dirname, "agent-database-host.js"), [], {
    serviceName: "OpenBot databases",
    stdio: ["ignore", "ignore", "pipe"],
  });
  let output = "";
  child.stderr?.on("data", (chunk: Buffer) => {
    output = (output + chunk.toString()).slice(-OUTPUT_TAIL_CHARS);
  });
  return {
    send: (request) => child.postMessage(request),
    onMessage: (listener) => {
      child.on("message", (message: AgentDatabaseHostMessage) => listener(message));
    },
    onExit: (listener) => {
      child.once("exit", (code) => listener(code));
    },
    recentOutput: () => output.trim(),
    kill: () => {
      child.kill();
    },
  };
}

export function checkDatabaseIntegrityOffMainThread(
  databasePath: string,
  usesHost: boolean,
): Effect.Effect<readonly unknown[] | null> {
  return (usesHost ? checkDatabaseIntegrityInHost(databasePath) : Effect.succeed(null)).pipe(
    Effect.flatMap((problems) =>
      problems === null ? checkDatabaseIntegrityInWorker(databasePath) : Effect.succeed(problems),
    ),
  );
}

function checkDatabaseIntegrityInHost(databasePath: string): Effect.Effect<readonly unknown[] | null> {
  return Effect.callback<readonly unknown[] | null>((resume) => {
    let host: AgentDatabaseHostProcess;
    try {
      host = spawnAgentDatabaseHost();
    } catch (error) {
      logger.warn("Could not start the database check process.", toLogValue(error));
      resume(Effect.succeed(null));
      return;
    }
    let settled = false;
    const settle = (problems: readonly unknown[] | null) => {
      if (settled) return;
      settled = true;
      clearTimeout(startDeadline);
      host.kill();
      resume(Effect.succeed(problems));
    };
    const startDeadline = setTimeout(() => {
      logger.warn("The database check process did not start in time.");
      settle(null);
    }, AGENT_DATABASE_LIMITS.hostStartDeadlineMs);
    host.onMessage((message) => {
      if ("kind" in message) {
        clearTimeout(startDeadline);
        host.send({ kind: "integrity-check", id: 1, databasePath });
      } else if (message.ok) {
        settle(message.result.rows.map((row) => row[0]));
      } else if (isDamagedDatabaseCode(message.failure.sqliteCode)) {
        settle([message.failure.message]);
      } else {
        logger.warn("The database check process could not run the check.", message.failure);
        settle(null);
      }
    });
    host.onExit(() => {
      if (!settled) logger.warn("The database check process stopped before the check ended.");
      settle(null);
    });
    return Effect.sync(() => settle(null));
  });
}
