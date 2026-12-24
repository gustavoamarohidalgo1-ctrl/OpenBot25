import { type Part, Session, USER } from "./session";

export const edits: Part = async (context) => {
  const s = new Session(context, "edits");
  await s.open("none");
  const begin = (alias: string, editId: string, agentId = "alpha") =>
    s.act(`begin ${alias} ${editId} ${agentId}`, () => s.mailbox.beginQueueEdit(agentId, s.delivery(alias), editId));
  const finish = (alias: string, editId: string, agentId = "alpha") =>
    s.act(`finish ${alias} ${editId} ${agentId}`, () => s.mailbox.finishQueueEdit(agentId, s.delivery(alias), editId));
  const retain = (alias: string, editId: string, drafts: string[], label = "") =>
    s.act(`retain ${alias} ${editId} ${label}`, () =>
      s.mailbox.retainQueueEditAttachments("alpha", s.delivery(alias), editId, drafts),
    );
  let saves = 0;
  const save = (
    alias: string,
    text: string,
    keep: string[] = [],
    drafts: string[] = [],
    editId?: string,
    sender?: { id: string; name: string },
  ) =>
    s.effect(`save ${++saves} ${alias} ${editId}`, (mailbox) =>
      mailbox.updateQueuedMessage("alpha", s.delivery(alias), text, keep, drafts, editId, sender),
    );
  const matches = (
    label: string,
    alias: string,
    editId: string,
    text: string,
    keep: string[] = [],
    drafts: string[] = [],
  ) =>
    s.step(`matches ${label}`, () => [
      s.mailbox.matchesFinishedQueueSave("alpha", s.delivery(alias), editId, text, keep, drafts),
      s.mailbox.finishedQueueEditAction("alpha", s.delivery(alias), editId),
    ]);

  const first = await s.draft("first.txt", "first é");
  await s.send("a", {
    draftIds: [first],
    text: `Look at @[first.txt](attachment:${first}) now`,
    senderMember: { id: "member-1", name: "Zoë" },
  });
  await s.send("b");
  await s.send("shared", { recipientAgentIds: ["alpha", "beta"] });
  await begin("a", "edit-1");
  await begin("a", "edit-1");
  await begin("a", "edit-2");
  await begin("a", "edit-1", "beta");
  await begin("none", "edit-1");
  await s.look("held");
  await finish("a", "edit-2");
  await finish("a", "edit-1", "beta");
  await finish("a", "edit-1");
  await finish("a", "edit-1");
  await matches("cancelled", "a", "edit-1", "x");

  await save("a", "Plain save é🚀 \u2028", [], [], undefined, { id: "member-2", name: "José 🚀" });
  await s.tree("plain save");
  await save("a", "  trimmed\u00a0 ", [], []);
  await save("a", " ", [], []);
  await save("a", "x".repeat(100_001), [], []);
  await save("a", "text", ["not-there"], []);
  await save("none", "text");
  await s.effect("save for other agent", (mailbox) =>
    mailbox.updateQueuedMessage("beta", s.delivery("a"), "x", [], []),
  );

  await begin("a", "edit-3");
  await save("a", "Not in the edit");
  await save("a", "Wrong edit", [], [], "edit-9");
  const drafts = [await s.draft("one.txt"), await s.draft("dos é.md", "# Dos"), await s.draft("three.json", "{}")];
  const [one = "", two = "", three = ""] = drafts;
  await retain("a", "edit-9", [one], "wrong edit");
  await retain("a", "edit-3", [one, one], "twice");
  await retain("a", "edit-3", [one, "gone"], "gone");
  await retain(
    "a",
    "edit-3",
    Array.from({ length: 11 }, (_, index) => `d${index}`),
    "eleven",
  );
  await retain("a", "edit-3", [], "none");
  await retain("a", "edit-3", [one, two, three], "three");
  await retain("a", "edit-3", [one], "again");
  await s.send("takes owned draft", { draftIds: [one] });
  await s.act("discard is allowed", () => s.run(s.mailbox.sweepExpiredDrafts()));
  await s.tree("retained");
  const text = ` Two files @[one.txt](attachment:${one}) and @[dos é.md](attachment:${two}) `;
  await save("a", text, [], [one, one], "edit-3");
  await save("a", text, [], ["gone"], "edit-3");
  await save("a", text, [], [one, two], "edit-3", { id: "member-3", name: "Three" });
  await s.look("saved");
  await s.tree("saved");
  await matches("same", "a", "edit-3", text, [], [one, two]);
  await matches("trimmed", "a", "edit-3", text.trim(), [], [one, two]);
  await matches("other files", "a", "edit-3", text, [], [two, one]);
  await matches("other edit", "a", "edit-4", text, [], [one, two]);
  await begin("a", "edit-3");
  await finish("a", "edit-3");

  await begin("a", "edit-5");
  const kept = s.mailbox.getDelivery(s.delivery("a"))?.managedAttachments.map(({ id }) => id) ?? [];
  await save("a", "Duplicate keep", [...kept, ...kept], [], "edit-5");
  await save("a", `Keep one @[x](attachment:${kept[1]})`, kept.slice(1), [three], "edit-5");
  await s.tree("kept one");
  await begin("a", "edit-6");
  await save("a", "", [], [], "edit-6");
  await save(
    "a",
    "",
    s.mailbox.getDelivery(s.delivery("a"))?.managedAttachments.map(({ id }) => id),
    [],
    "edit-6",
  );
  await begin("a", "edit-7");
  await save("a", "No files", [], [], "edit-7");
  await s.tree("no files");
  await s.step("stored outcomes", () =>
    s.database.connection
      .prepare(
        "SELECT json_extract(delivery_json, '$.finishedEditOutcomes.\"edit-7\"') AS outcome FROM projection_deliveries WHERE delivery_id = ?",
      )
      .all(s.delivery("a")),
  );

  await begin("b", "edit-b");
  const owned = await s.draft("owned.txt");
  const other = await s.draft("other.txt");
  await retain("b", "edit-b", [owned], "owned");
  await begin("shared", "edit-s");
  await retain("shared", "edit-s", [other], "other");
  await retain("shared", "edit-s", [owned], "of another edit");
  await save("shared", "Steal", [], [owned], "edit-s");
  await s.effect("start held", (mailbox) => mailbox.markStarting(s.delivery("b")));
  await s.effect("steer held", (mailbox) => mailbox.markSteering(s.delivery("b"), "alpha-1"));
  await s.effect("move held", (mailbox) => mailbox.moveToTask("alpha", s.delivery("b"), "task-1"));
  await s.act("discard owned", () => s.run(s.mailbox.discardDraft(owned)));
  await finish("shared", "edit-s");
  await s.reopen();
  await s.tree("reopened");
  await begin("b", "edit-b");
  await finish("b", "edit-b");
  await s.effect("start free", (mailbox) => mailbox.markStarting(s.delivery("b")));
  await begin("b", "edit-c");
  await save("b", "Too late");
  await staleHold(s);
  await whileSaving(s);
  s.close();
};

async function staleHold(s: Session): Promise<void> {
  const setEdit = (alias: string, editId: string) =>
    s.database.connection
      .prepare(
        "UPDATE projection_deliveries SET delivery_json = json_set(delivery_json, '$.editId', ?) WHERE delivery_id = ?",
      )
      .run(editId, s.delivery(alias));
  await s.send("stale");
  await s.send("stale steer");
  await s.act("edit without hold", () => {
    setEdit("stale", "edit-old");
    setEdit("stale steer", "edit-older");
    s.mailbox.restorePersistedState();
  });
  await s.look("edit without hold");
  await s.effect("steer without hold", (mailbox) => mailbox.markSteering(s.delivery("stale steer"), "alpha-2"));
  await s.effect("start without hold", (mailbox) => mailbox.markStarting(s.delivery("stale")), "full");
}

async function whileSaving(s: Session): Promise<void> {
  await s.send("saving");
  const id = s.delivery("saving");
  const draft = await s.draft("slow.txt", "slow", "text/plain", { preserveOnRestart: true });
  const attempts = {
    begin: () => s.mailbox.beginQueueEdit("alpha", id, "edit-x"),
    retain: () => s.mailbox.retainQueueEditAttachments("alpha", id, "edit-x", []),
    finish: () => s.mailbox.finishQueueEdit("alpha", id, "edit-x"),
    "cancel now": () => s.mailbox.cancelNow("alpha", id),
    start: () => s.run(s.mailbox.markStarting(id)),
    steer: () => s.run(s.mailbox.markSteering(id, "alpha-3")),
    move: () => s.run(s.mailbox.moveToTask("alpha", id, "task-1")),
    "save again": () => s.run(s.mailbox.updateQueuedMessage("alpha", id, "Second", [], [])),
  };
  await s.act("save in progress", async () => {
    const saving = s.run(s.mailbox.updateQueuedMessage("alpha", id, "First", [], [draft]));
    const answers: Record<string, string> = {};
    const waiting = Object.entries(attempts).map(async ([label, attempt]) => {
      try {
        await attempt();
        answers[label] = "done";
      } catch (error) {
        answers[label] = String(error);
      }
    });
    const next = s.mailbox.nextQueued("alpha")?.delivery.id ?? null;
    await Promise.all(waiting);
    await saving;
    return { answers: Object.fromEntries(Object.keys(attempts).map((label) => [label, answers[label]])), next };
  });
  await s.effect("react after", (mailbox) => mailbox.setReaction("alpha", id, USER, "👍"), "full");
}
