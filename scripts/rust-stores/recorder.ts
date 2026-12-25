import { realpathSync } from "node:fs";
import { databaseRows } from "../../src/backend/database/database-rows";
import type { OpenBotDatabase } from "../../src/backend/openbot-database";

const UUID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/giu;
const TIME = /\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/gu;
const SKIPPED_TABLE = /^sqlite_(temp_)?schema$|_(migrations|data|idx|docsize|config|content)$/u;
const HOUR = 3_600_000;

export type Scenario<Stores> = (context: ScenarioContext<Stores>) => Promise<void>;

export interface ScenarioContext<Stores> {
  readonly database: OpenBotDatabase;
  readonly stores: Stores;
  readonly step: <Value>(name: string, run: () => Value) => Promise<Awaited<Value>>;
}

export type AcceptedChanges<Context> = Readonly<
  Record<string, { readonly steps: readonly string[]; readonly check: (context: Context) => Promise<void> }>
>;

const LABEL = /#\d+/gu;
const LABEL_LIST = /\["\\"#\d+\\""(?:,"\\"#\d+\\"")+\]/gu;

export const stepName = (line: string): string => line.split(/ (?:=>|!!) /u, 1)[0] ?? line;

export function withOwnLabels(lines: readonly string[]): string[] {
  const labels = new Map<string, string>();
  const relabel = (label: string) => {
    const own = labels.get(label) ?? `#${labels.size + 1}`;
    labels.set(label, own);
    return own;
  };
  return lines.map((line) =>
    line.replace(LABEL, relabel).replace(LABEL_LIST, (list) => `[${list.slice(1, -1).split(",").sort().join(",")}]`),
  );
}

class Unordered {
  constructor(readonly items: readonly unknown[]) {}
}

export const unordered = (items: readonly unknown[]) => new Unordered(items);

export class Recorder {
  readonly #directories: readonly string[];
  readonly #startedAt = Date.now();
  readonly #labels = new Map<string, string>();
  readonly #lines: string[] = [];

  constructor(directory: string) {
    this.#directories = [realpathSync(directory), directory];
  }

  readonly step = async <Value>(name: string, run: () => Value): Promise<Awaited<Value>> => {
    await nextMillisecond();
    let value: Awaited<Value>;
    try {
      value = await run();
    } catch (error) {
      this.#lines.push(`${name} !! ${this.#mask(error instanceof Error ? error.message : String(error))}`);
      return JSON.parse("null");
    }
    this.#lines.push(`${name} => ${this.#show(value)}`);
    return value;
  };

  dump(database: OpenBotDatabase): void {
    const db = database.connection;
    const tables = databaseRows(
      db.prepare("SELECT name, wr FROM pragma_table_list WHERE schema = 'main' AND type <> 'view' ORDER BY name").all(),
    );
    for (const { name, wr } of tables) {
      if (SKIPPED_TABLE.test(String(name))) continue;
      const order = wr === 1 ? "" : " ORDER BY rowid";
      const rows = databaseRows(db.prepare(`SELECT * FROM "${String(name)}"${order}`).all()).map((row) =>
        this.#show(row),
      );
      if (wr === 1) rows.sort();
      for (const row of rows) this.#lines.push(`${String(name)}: ${row}`);
    }
  }

  text(): string {
    return `${this.#lines.join("\n")}\n`;
  }

  #label(id: string): string {
    const key = id.toLowerCase();
    const label = this.#labels.get(key) ?? `#${this.#labels.size + 1}`;
    this.#labels.set(key, label);
    return label;
  }

  #mask(text: string): string {
    return this.#directories
      .reduce((shown, directory) => shown.replaceAll(directory, "<dir>"), text)
      .replace(UUID, (id) => this.#label(id))
      .replace(TIME, (time) => (Math.abs(Date.parse(time) - this.#startedAt) < HOUR ? "<now>" : time));
  }

  #show(value: unknown): string {
    const text = JSON.stringify(value, (_key, entry: unknown) => {
      if (entry instanceof Unordered) return entry.items.map((item) => this.#show(item)).sort();
      if (entry instanceof Map) return { map: [...entry] };
      if (entry instanceof Set) return { set: [...entry] };
      if (typeof entry === "bigint") return `${entry}n`;
      if (entry instanceof Uint8Array) return { hex: Buffer.from(entry).toString("hex") };
      return entry;
    });
    return this.#mask(text ?? "null");
  }
}

const nextMillisecond = () => new Promise<void>((resolve) => setTimeout(resolve, 2));
