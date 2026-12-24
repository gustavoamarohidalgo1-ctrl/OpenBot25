import type { BrowserActionHistoryEntry, BrowserDiagnosticEntry } from "@openbot/contracts/ipc";
import { redactText } from "@openbot/logging";
import type { BrowserHistoryCursor } from "./browser-diagnostics-types";
import { snapshotReply } from "./browser-snapshot-native";
import type { NativeRecord } from "./native-protocol-types";
import { wholeTextSlice } from "./whole-text-slice";

const HISTORY_LIMIT = 100;
const MAX_TEXT = 500;

type DiagnosticsSnapshot = NativeRecord<
  "BrowserDiagnosticsSnapshot",
  [BrowserDiagnosticEntry, BrowserActionHistoryEntry, BrowserHistoryCursor]
>;

function boundedText(text: string): string {
  const redacted = redactText(text);
  const bounded = redacted.length > MAX_TEXT ? `${wholeTextSlice(redacted, MAX_TEXT)}…` : redacted;
  return Buffer.from(bounded).toString();
}

function push<T extends object>(entries: (T & { timestamp: string })[], entry: T) {
  entries.push({ ...entry, timestamp: new Date().toISOString() });
  if (entries.length > HISTORY_LIMIT) entries.shift();
}

export class BrowserDiagnostics {
  readonly #diagnostics: BrowserDiagnosticEntry[] = [];
  readonly #actions: BrowserActionHistoryEntry[] = [];
  readonly #added = { diagnostics: 0, actions: 0 };
  #delivered: BrowserHistoryCursor = { diagnostics: 0, actions: 0 };
  #statusDiagnostics = 0;

  add(entry: Omit<BrowserDiagnosticEntry, "timestamp">): void {
    push(this.#diagnostics, { ...entry, message: boundedText(entry.message) });
    this.#added.diagnostics += 1;
  }

  action(entry: Omit<BrowserActionHistoryEntry, "timestamp">): void {
    const { target, detail } = entry;
    push(this.#actions, {
      ...entry,
      ...(target === undefined ? {} : { target: boundedText(target) }),
      ...(detail === undefined ? {} : { detail: boundedText(detail) }),
    });
    this.#added.actions += 1;
  }

  #counts() {
    return {
      items: this.#diagnostics,
      addedDiagnostics: this.#added.diagnostics,
      deliveredDiagnostics: this.#delivered.diagnostics,
    };
  }

  snapshot() {
    return snapshotReply<"snapshotDiagnostics", DiagnosticsSnapshot>("snapshotDiagnostics", "diagnosticsSnapshot", {
      ...this.#counts(),
      agents: this.#actions,
      addedActions: this.#added.actions,
      deliveredActions: this.#delivered.actions,
    });
  }

  takeStatusErrors() {
    const { errors, statusDiagnostics } = snapshotReply<
      "snapshotStatusErrors",
      { errors: BrowserDiagnosticEntry[]; statusDiagnostics: number }
    >("snapshotStatusErrors", "diagnosticsStatusErrors", {
      ...this.#counts(),
      statusDiagnostics: this.#statusDiagnostics,
    });
    this.#statusDiagnostics = statusDiagnostics;
    return errors;
  }

  delivered({ diagnostics, actions }: BrowserHistoryCursor): void {
    this.#delivered = {
      diagnostics: Math.max(this.#delivered.diagnostics, diagnostics),
      actions: Math.max(this.#delivered.actions, actions),
    };
  }

  clearDiagnostics(): void {
    this.#diagnostics.length = 0;
  }

  get errorCount(): number {
    return this.#diagnostics.filter(({ level }) => level === "error").length;
  }
}
