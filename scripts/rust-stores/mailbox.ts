import { runCauseEffect } from "../../src/backend/effect-boundary";
import { MailboxStore } from "../../src/backend/mailbox-store";
import { OpenBotDatabase } from "../../src/backend/openbot-database";
import { fileMethods } from "../../src/backend/rust-stores";
import { savedMailboxRows, saveMailboxRows } from "../mailbox-rows";
import { accepted } from "./mailbox/accepted";
import { badRows } from "./mailbox/badRows";
import { edits } from "./mailbox/edits";
import { failures } from "./mailbox/failures";
import { fileErrors } from "./mailbox/fileErrors";
import { files } from "./mailbox/files";
import { opening } from "./mailbox/opening";
import { persistence } from "./mailbox/persistence";
import { queue } from "./mailbox/queue";
import { races } from "./mailbox/races";
import { removals } from "./mailbox/removals";
import { requests } from "./mailbox/requests";
import { restarts } from "./mailbox/restarts";
import { type Stores, TABLES } from "./mailbox/session";
import { texts } from "./mailbox/texts";
import { transitions } from "./mailbox/transitions";
import { turns } from "./mailbox/turns";
import { undo } from "./mailbox/undo";
import { workload } from "./mailbox/workload";
import type { Scenario } from "./recorder";

export { accepted };

const instances = fileMethods<{
  create: () => number;
  remove: (instance: number) => void;
  staleIndexes: (instance: number) => string[];
}>("mailbox");
const instanceIds = new WeakMap<MailboxStore, number>();

function openMailbox(...input: ConstructorParameters<typeof MailboxStore>): MailboxStore {
  const lastId = instances.create();
  instances.remove(lastId);
  const mailbox = new MailboxStore(...input);
  instanceIds.set(mailbox, lastId + 1);
  return mailbox;
}

export const stores = (): Stores => ({
  run: runCauseEffect,
  database: (folder) => new OpenBotDatabase(folder),
  mailbox: openMailbox,
  staleIndexes: (mailbox) => instances.staleIndexes(instanceIds.get(mailbox) ?? 0),
  savedRows: savedMailboxRows,
  saveRows: saveMailboxRows,
});

const PARTS = [
  queue,
  transitions,
  edits,
  requests,
  files,
  removals,
  failures,
  persistence,
  restarts,
  opening,
  races,
  undo,
  fileErrors,
  badRows,
  texts,
  turns,
  workload,
];

export const scenario: Scenario<Stores> = async (context) => {
  await context.step("mailbox columns", () =>
    TABLES.map((table) => {
      const columns = context.database.connection.prepare("SELECT name FROM pragma_table_info(?)").all(table);
      return [table, ...columns.map((column) => String(column.name))];
    }),
  );
  for (const part of PARTS) await part(context);
};
