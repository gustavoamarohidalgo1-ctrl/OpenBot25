import {
  BROWSER_ELEMENT_NOTE_LIMITS,
  type BrowserElementNote,
  type BrowserElementPickerLabels,
} from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import { Effect, Option } from "effect";
import { type BrowserOperationError, browserCall, browserFailure } from "./browser-effects";
import type { PreparedNoteEvent } from "./browser-element-notes-native-types";
import {
  PICKER_NEXT_SCRIPT,
  PICKER_POLL_TIMEOUT_MS,
  PICKER_STOP_SCRIPT,
  PICKER_WORLD,
  type PickerEvent,
  pickerOpenScript,
  pickerPinsScript,
  pickerScript,
} from "./browser-element-picker";
import { type BrowserHostElementNotes, type BrowserHostTab, currentTabUrl } from "./browser-host-tab";
import { snapshotReply } from "./browser-snapshot-native";
import { nativeInlineAdapter, requireNative } from "./native-request";

const native = nativeInlineAdapter("browser-element-notes", "openbot_native_browser_element_notes_v1");

const pageUrl = (tab: BrowserHostTab) =>
  native.required.pageUrlNative(tab.engine.scrubText(currentTabUrl(tab)), BROWSER_ELEMENT_NOTE_LIMITS.url);

const pagePins = (tab: BrowserHostTab) =>
  requireNative(
    native.decode("pagePinsNative", { op: "pagePins", url: pageUrl(tab), notes: tab.elementNotes?.notes ?? [] }),
  );

function elementNotes(tab: BrowserHostTab): BrowserHostElementNotes {
  tab.elementNotes ??= { picking: false, labels: null, notes: [], generation: 0 };
  return tab.elementNotes;
}

const runScript = (tab: BrowserHostTab, code: string): Effect.Effect<unknown, BrowserOperationError> =>
  browserCall(() =>
    tab.contents.isDestroyed()
      ? Promise.resolve(undefined)
      : tab.contents.executeJavaScriptInIsolatedWorld(PICKER_WORLD, [{ code }]),
  );

const tryScript = (tab: BrowserHostTab, code: string) => runScript(tab, code).pipe(Effect.ignore);

const requireAvailable = (tab: BrowserHostTab): Effect.Effect<void, BrowserOperationError> =>
  tab.secret || tab.secretDocument
    ? Effect.fail(browserFailure(new Error(sourceText("error.backend.browserElementNotesUnavailable"))))
    : Effect.void;

export class BrowserElementNotePicker {
  readonly #changed: () => void;
  constructor(changed: () => void) {
    this.#changed = changed;
  }

  readonly start = Effect.fn("BrowserElementNotePicker.start")(function* (
    this: BrowserElementNotePicker,
    tab: BrowserHostTab,
    labels: BrowserElementPickerLabels,
  ): Effect.fn.Return<void, BrowserOperationError> {
    yield* requireAvailable(tab);
    elementNotes(tab).labels = labels;
    yield* this.#pick(tab);
  }).bind(this);

  readonly stop = Effect.fn("BrowserElementNotePicker.stop")(function* (
    this: BrowserElementNotePicker,
    tab: BrowserHostTab,
  ): Effect.fn.Return<void, BrowserOperationError> {
    if (tab.elementNotes?.picking) yield* this.#end(tab, tab.elementNotes);
  }).bind(this);

  readonly remove = Effect.fn("BrowserElementNotePicker.remove")(function* (
    this: BrowserElementNotePicker,
    tab: BrowserHostTab,
    id: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    const state = tab.elementNotes;
    if (!state?.notes.some((note) => note.id === id)) return;
    state.notes = state.notes.filter((note) => note.id !== id);
    this.#changed();
    if (state.picking) yield* tryScript(tab, pickerPinsScript(pagePins(tab)));
  }).bind(this);

  readonly open = Effect.fn("BrowserElementNotePicker.open")(function* (
    this: BrowserElementNotePicker,
    tab: BrowserHostTab,
    id: string,
  ): Effect.fn.Return<void, BrowserOperationError> {
    yield* requireAvailable(tab);
    const state = tab.elementNotes;
    const note = state?.notes.find((candidate) => candidate.id === id);
    if (!state || !note || note.url !== pageUrl(tab)) return;
    if (!state.picking) {
      if (!state.labels) return;
      yield* this.#pick(tab);
    }
    yield* tryScript(tab, pickerOpenScript(id));
  }).bind(this);

  readonly take = Effect.fn("BrowserElementNotePicker.take")(function* (
    this: BrowserElementNotePicker,
    tab: BrowserHostTab,
  ): Effect.fn.Return<BrowserElementNote[], BrowserOperationError> {
    const state = tab.elementNotes;
    if (!state) return [];
    const { notes } = state;
    state.notes = [];
    yield* this.#end(tab, state);
    return notes;
  }).bind(this);

  pageLoaded(tab: BrowserHostTab): void {
    if (!tab.elementNotes?.picking) return;
    const next = tab.secret || tab.secretDocument ? this.stop(tab) : this.#show(tab);
    Effect.runFork(next.pipe(Effect.ignore));
  }

  pageChanged(tab: BrowserHostTab): void {
    if (tab.elementNotes?.picking) Effect.runFork(tryScript(tab, pickerPinsScript(pagePins(tab))));
  }

  #pick(tab: BrowserHostTab) {
    elementNotes(tab).picking = true;
    this.#changed();
    return this.#show(tab);
  }

  #end(tab: BrowserHostTab, state: BrowserHostElementNotes): Effect.Effect<void, BrowserOperationError> {
    const { picking } = state;
    state.picking = false;
    state.generation += 1;
    this.#changed();
    return picking ? tryScript(tab, PICKER_STOP_SCRIPT) : Effect.void;
  }

  #show(tab: BrowserHostTab): Effect.Effect<void, BrowserOperationError> {
    const state = elementNotes(tab);
    if (!state.labels) return Effect.void;
    state.generation += 1;
    const poll = this.#poll(tab, state.generation).pipe(
      Effect.ignore,
      Effect.forkIn(tab.scope, { startImmediately: true }),
    );
    return runScript(tab, pickerScript(state.labels, pagePins(tab))).pipe(Effect.andThen(poll), Effect.asVoid);
  }

  readonly #poll = Effect.fnUntraced(function* (
    this: BrowserElementNotePicker,
    tab: BrowserHostTab,
    generation: number,
  ) {
    const isCurrent = () => tab.elementNotes?.generation === generation && tab.elementNotes.picking;
    while (isCurrent()) {
      const reply = yield* runScript(tab, PICKER_NEXT_SCRIPT).pipe(Effect.timeoutOption(PICKER_POLL_TIMEOUT_MS));
      if (Option.isNone(reply)) continue;
      const events = snapshotReply("snapshotPickerEvents", "decodePickerEvents", {
        value: reply.value ?? null,
        limits: BROWSER_ELEMENT_NOTE_LIMITS,
      });
      if (!events || !isCurrent()) return;
      if (events.length) this.#apply(tab, events);
    }
  }).bind(this);

  #apply(tab: BrowserHostTab, pickerEvents: readonly PickerEvent[]) {
    const scrub = (text: string) => tab.engine.scrubText(text);
    const events: PreparedNoteEvent[] = pickerEvents.map((event) => {
      if (event.kind !== "save") return event;
      const { note } = event;
      return {
        kind: "save",
        note: {
          id: note.id,
          text: scrub(note.text),
          label: scrub(note.label),
          html: scrub(note.html),
          elementText: scrub(note.elementText),
          selector: scrub(note.selector),
          source: scrub(note.source),
          url: pageUrl(tab),
        },
      };
    });
    const state = elementNotes(tab);
    const { notes, stopped } = requireNative(
      native.decode("applyEventsNative", {
        op: "applyEvents",
        events,
        notes: state.notes,
        limit: BROWSER_ELEMENT_NOTE_LIMITS.notes,
      }),
    );
    state.notes = notes;
    if (stopped) Effect.runFork(this.#end(tab, state));
    else {
      this.#changed();
      this.pageChanged(tab);
    }
  }
}
