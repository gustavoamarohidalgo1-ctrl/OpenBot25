import { createMuseAgentClient } from "../src/backend/muse-daemon-client";
import { compareWithRecording } from "./provider-fakes/client-cases";
import { museCases } from "./provider-fakes/muse-cases";

await compareWithRecording("muse", museCases, (cli, options, env) =>
  createMuseAgentClient(cli, { apiKey: () => null, requestTimeoutMs: 20_000, env, ...options }),
);
