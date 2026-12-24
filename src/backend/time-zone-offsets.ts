const MINUTE_MS = 60_000;
const DAY_MS = 86_400_000;
export const WINDOW_START_MS = Date.UTC(2015, 0, 1);
export const WINDOW_END_MS = Date.UTC(Math.max(2040, new Date().getUTCFullYear() + 20), 0, 1);

export interface TimeZoneOffsets {
  readonly windowStartMs: number;
  readonly windowEndMs: number;
  readonly baseOffsetMs: number;
  readonly transitions: ReadonlyArray<readonly [at: number, offsetMs: number]>;
}

const known = new Map<string, TimeZoneOffsets>();

function readOffsets(timeZone: string): TimeZoneOffsets {
  const { format } = new Intl.DateTimeFormat("sv-SE", { timeZone, dateStyle: "short", timeStyle: "short" });
  const offsetAt = (at: number) =>
    Date.parse(`${format(at).replace(" ", "T")}Z`) - Math.floor(at / MINUTE_MS) * MINUTE_MS;
  const transitions: Array<[number, number]> = [];
  function search(from: number, to: number): void {
    const offset = offsetAt(to);
    if (offset === offsetAt(from)) return;
    if (to - from <= MINUTE_MS) {
      transitions.push([to, offset]);
      return;
    }
    const middle = from + Math.ceil((to - from) / 2 / MINUTE_MS) * MINUTE_MS;
    search(from, middle);
    search(middle, to);
  }
  for (let at = WINDOW_START_MS; at < WINDOW_END_MS; at += DAY_MS) {
    search(at, Math.min(at + DAY_MS, WINDOW_END_MS - MINUTE_MS));
  }
  return {
    windowStartMs: WINDOW_START_MS,
    windowEndMs: WINDOW_END_MS,
    baseOffsetMs: offsetAt(WINDOW_START_MS),
    transitions,
  };
}

export function timeZoneOffsets(timeZone: string): TimeZoneOffsets {
  const offsets = known.get(timeZone) ?? readOffsets(timeZone);
  known.set(timeZone, offsets);
  return offsets;
}

export function timeZoneOffsetsJson(timeZone: string): string {
  try {
    return JSON.stringify(timeZoneOffsets(timeZone));
  } catch (error) {
    return JSON.stringify({ problem: error instanceof Error ? error.message : timeZone });
  }
}
