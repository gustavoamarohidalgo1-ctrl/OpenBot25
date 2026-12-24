import { createCodexAppServerClient } from "../src/backend/codex-daemon-client";
import { compareWithRecording } from "./provider-fakes/client-cases";
import { codexCases } from "./provider-fakes/codex-cases";

await compareWithRecording("codex", codexCases, (cli, options, env) =>
  createCodexAppServerClient(
    options?.executable ?? cli.executable,
    options?.timeoutMs,
    { ...env, ...options?.env },
    undefined,
    options?.configOverrides,
  ),
);
