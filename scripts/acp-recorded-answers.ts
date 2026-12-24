import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";

const RECORDING = resolve(import.meta.dirname, "fixtures/acp-state-answers.json");

export async function assertRecordedAnswer(name: string, answer: object): Promise<void> {
  const answers: Readonly<Record<string, unknown>> = JSON.parse(await readFile(RECORDING, "utf8"));
  assert.deepEqual(
    JSON.parse(JSON.stringify({ ...answer, label: undefined })),
    answers[name],
    `The Rust ACP client does not give the recorded answer of ${name}.`,
  );
}
