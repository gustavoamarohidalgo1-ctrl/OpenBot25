import { nativeCall } from "./native-request";
import type { DiagnosticPushResult, DiagnosticStream } from "./stderr-diagnostics-types";

const CHUNK_LIMIT = 64 * 1024;
const DIAGNOSTIC_LIMIT = 2_000;
const EMPTY = {
  pending: "",
  cursor: 0,
  depth: 0,
  inString: false,
  escaped: false,
  inspect: false,
  quote: '"',
  undecided: null,
  dropping: false,
};
const callNative = nativeCall("openbot_native_stderr_diagnostics_v1");

export const shortenDiagnostic = (text: string) =>
  callNative<{ value: string }>({ op: "shortenDiagnostic", text, limit: DIAGNOSTIC_LIMIT }).value;

export const stripAnsiSequences = (text: string) => callNative<{ value: string }>({ op: "stripAnsi", text }).value;

export function createDiagnosticStream({
  redact,
  emit,
  limit = CHUNK_LIMIT,
}: {
  redact: (value: string) => string;
  emit: (message: string) => void;
  limit?: number | undefined;
}): DiagnosticStream {
  let state: Omit<DiagnosticPushResult, "emitted"> = EMPTY;
  const send = (text: string) => {
    const message = redact(text);
    if (message) emit(message);
  };
  return {
    push(chunk) {
      const { emitted, ...next } = callNative<DiagnosticPushResult>({ op: "push", ...state, chunk, limit });
      state = next;
      emitted.forEach(send);
    },
    flush() {
      const rest = state.dropping ? "" : state.pending;
      state = EMPTY;
      if (rest) send(stripAnsiSequences(rest).trim());
    },
  };
}
