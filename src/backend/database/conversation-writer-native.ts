import { Effect } from "effect";
import type { NativeRecord } from "../native-protocol-types";
import type { WriterCommands } from "./conversation-writer-native-types";
import { type LineProcess, startLineProcess } from "./line-process";

const DEADLINE_MS = 15_000;
const asError = (cause: unknown) => (cause instanceof Error ? cause : new Error(String(cause)));

export class ConversationWriterService {
  #process: LineProcess | null = null;
  #starting: Promise<LineProcess> | null = null;

  constructor(readonly source: NativeRecord<"ConversationWriterNativeSource">) {}

  run<K extends keyof WriterCommands>(
    kind: K,
    input: WriterCommands[K][0],
  ): Effect.Effect<WriterCommands[K][1], Error> {
    const send = async () => {
      const writer = await this.#ready();
      const reply = Effect.tryPromise({
        try: (signal: AbortSignal) => writer.run<WriterCommands[K][1]>({ command: { kind, input } }, signal),
        catch: asError,
      });
      const late = new Error(`The conversation writer process exceeded ${DEADLINE_MS} ms.`);
      return Effect.runPromise(
        reply.pipe(Effect.timeoutOrElse({ duration: DEADLINE_MS, orElse: () => Effect.fail(late) })),
      );
    };
    return Effect.tryPromise({ try: send, catch: asError });
  }

  closeSync(): void {
    this.#process?.kill();
    this.#process = null;
  }

  async #ready(): Promise<LineProcess> {
    if (this.#process?.alive()) return this.#process;
    const { nativePath, databasePath } = this.source;
    this.#starting ??= startLineProcess("conversation writer", nativePath, [databasePath]).finally(() => {
      this.#starting = null;
    });
    const started = await this.#starting;
    this.#process = started;
    return started;
  }
}
