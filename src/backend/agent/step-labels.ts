import { homedir } from "node:os";
import { basename } from "node:path";
import { sourceText } from "@openbot/i18n/source";
import { redactText } from "@openbot/logging";
import { nativeLibrary, requireNative } from "../native-request";
import type { ThreadItem } from "../protocol";

type ValueStep = "webSearching" | "urlFetching" | "fileReading" | "textSearching" | "filesListing" | "commandRunning";
type PlainStep =
  | "filesLooking"
  | "filesReading"
  | "folderSizesMeasuring"
  | "diskSpaceChecking"
  | "processesChecking"
  | "filesSearchingText"
  | "gitChecking";
type Step = { kind: ValueStep | PlainStep | null; value: string | null; quoted: boolean };

const QUOTE_LIMIT = 48;
const callNative = nativeLibrary("agent/step-labels");

function quote(value: string): string {
  const redacted = redactText(value.trim());
  return redacted.length > QUOTE_LIMIT ? `${redacted.slice(0, QUOTE_LIMIT - 1).replace(/\p{Cs}$/u, "")}…` : redacted;
}

export function stepLabel(item: ThreadItem): string | null {
  const { kind, value, quoted } = requireNative(callNative<Step>({ op: "stepLabel", item }));
  if (kind === null) return null;
  const text = value ?? "";
  const path = text.replace(/^['"]|['"]$/g, "");
  const home = homedir();
  return sourceText(`status.agent.${kind}`, {
    query: quote(text),
    host: text,
    name: quote(basename(path) || text),
    path: quote(path === home || path.startsWith(`${home}/`) ? `~${path.slice(home.length)}` : path),
    program: quoted ? quote(text) : text,
  });
}
