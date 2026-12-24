import { AT, deliveryRow, fileRow, legacyState, messageRow, writeLegacy } from "./legacy";
import { agent, type Part, routine, Session, USER } from "./session";

const ENDINGS =
  `png jpg jpeg gif webp avif mp3 m4a wav aac ogg oga opus flac mov mp4 webm zip pdf svg eml doc docx odt rtf
 xls xlsx ods ppt pptx odp md markdown html htm json jsonl ipynb txt csv tsv log xml yaml yml toml ini sh py rs ts tsx
 css sql ics vcf exe bin heic tar gz PNG Svg`.split(/\s+/u);
const NAMES = ["Dockerfile", "makefile", "Procfile", "README", ".env", "dot.", "a.b.PDF", ".png", "é.md", "", "x.txt "];
const TYPES = [
  "",
  " ",
  "text/plain",
  "text/html; charset=utf-8",
  "application/json",
  "application/pdf",
  "message/rfc822",
  "image/png",
  "image/svg+xml",
  "IMAGE/SVG+XML ; x=1",
  "image/svg+xml; charset=utf-8",
  "audio/webm",
  "video/mp4",
  "application/zip",
  " image/png ",
  "odd",
];

export const texts: Part = async (context) => {
  await fileTypes(context);
  await duplicatePaths(context);
  await references(context);
  await limits(context);
  await otherSenders(context);
};

async function fileTypes(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "file-types", true);
  const byName = [...ENDINGS.map((ending) => `file.${ending}`), ...NAMES].map((name, index) =>
    fileRow(`n${index}`, { name, mimeType: "" }),
  );
  const byType = ["file.txt", "file.svg", "file.zip", "file", "file.png"].flatMap((name, column) =>
    TYPES.map((mimeType, index) =>
      fileRow(`t${column}-${index}`, { name, mimeType, previewUrl: "openbot-attachment://file/x" }),
    ),
  );
  writeLegacy(
    s,
    legacyState({
      messages: [messageRow("m1", { attachments: byName }), messageRow("m2", { attachments: byType })],
      deliveries: [deliveryRow("d1", "m1", { queueOrder: 0 }), deliveryRow("d2", "m2", { queueOrder: 1 })],
      generatedAttachments: byName.map((file, index) => ({ ...file, id: `g${index}`, ownerAgentId: "alpha" })),
    }),
  );
  await s.open("none");
  for (const id of ["d1", "d2"]) await s.ask(id, () => s.mailbox.getDelivery(id)?.delivery.attachments ?? []);
  await s.ask("generated", () => s.mailbox.listStoredFiles().map(({ attachment }) => attachment));
  s.close();
  const copied = new Session(context, "copied-types");
  await copied.open("none");
  for (let first = 0; first < ENDINGS.length; first += 10) {
    const names = ENDINGS.slice(first, first + 10).map((ending) => copied.source(`${first}/file.${ending}`, "text"));
    await copied.send(`types ${first}`, { sourcePaths: names }, "none");
  }
  await copied.look("copied", "light");
  copied.close();
}

async function duplicatePaths(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "duplicate-paths", true);
  const twice = (id: string, name: string) => fileRow(id, { path: `/none/${name}` });
  writeLegacy(
    s,
    legacyState({
      messages: [
        messageRow("m1", { attachments: [twice("one", "first"), twice("one", "second"), twice("two", "third")] }),
        messageRow("m2", { attachments: [twice("one", "fourth")], voiceRecording: twice("voice", "fifth") }),
        messageRow("m3", { voiceRecording: twice("two", "sixth") }),
        messageRow("m4", { attachments: [{ ...twice("gone", "seventh"), deletedAt: AT }] }),
      ],
      deliveries: ["m1", "m2", "m3", "m4"].map((id, index) => deliveryRow(`d${index}`, id, { queueOrder: index })),
      generatedAttachments: [twice("made", "eighth"), twice("gone", "ninth"), twice("one", "tenth")],
    }),
  );
  await s.open("none");
  for (const ids of [
    ["one"],
    ["two", "one"],
    ["voice", "gone"],
    ["made", "one", "none"],
    ["gone"],
    ["made", "voice", "two"],
  ])
    await s.ask(ids.join(" "), () => ({
      paths: [...s.mailbox.attachmentPaths(new Set(ids))],
      single: ids.map((id) => s.mailbox.attachmentPath(id)),
    }));
  await s.effect("delete twice", (mailbox) => mailbox.deleteStoredFile("one"), "full");
  s.close();
}

const texted = (id: string) => ({
  good: `See @[name](attachment:${id}) now`,
  twice: `@[a](attachment:${id})@[b](attachment:${id})`,
  unknown: "See @[other é](attachment:nothing) now",
  "no name": `@[](attachment:${id})`,
  "no id": "@[name](attachment:)",
  "line in name": `@[na\nme](attachment:${id})`,
  "return in name": `@[na\rme](attachment:${id})`,
  "line in id": `@[name](attachment:${id}\n) end`,
  "return in id": `@[name](attachment:x\r) end`,
  "open name": "Text @[name",
  "open id": `Text @[name](attachment:${id}`,
  "other link": `@[name](file:${id}) @[name] (attachment:${id})`,
  "start in name": `@[@[name](attachment:${id})`,
  "start in id": `@[one](attachment:@[two](attachment:${id})`,
  "bracket in name": `@[a]b](attachment:${id})`,
  "spaces in name": `@[  ](attachment:${id})`,
  "spaces in id": `@[name](attachment: ${id} )`,
  "bad then good": `@[bad](attachment: @[é🚀 name](attachment:${id})`,
  "half emoji": `\ud83d@[name](attachment:${id})\ude80`,
});

async function references(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "references");
  await s.open("none");
  s.channels.add("channel-1");
  for (const [index, label] of Object.keys(texted("")).entries()) {
    const name = index % 2 === 0 ? "file.txt" : "odd ](x) é.txt";
    const draft = await s.draft(name);
    const text = Object.values(texted(draft))[index] ?? "";
    await s.send(label, { draftIds: [draft], text }, "none");
    await s.ask(label, () => s.mailbox.getDelivery(s.delivery(label))?.delivery.text);
    const second = await s.draft(name);
    const [kept] = s.mailbox.getDelivery(s.delivery(label))?.managedAttachments ?? [];
    const edited = `${Object.values(texted(second))[index]} ${Object.values(texted(kept?.id ?? ""))[index]}`;
    await s.effect(
      `edit ${label}`,
      (mailbox) => mailbox.updateQueuedMessage("alpha", s.delivery(label), edited, kept ? [kept.id] : [], [second]),
      "none",
    );
    await s.ask(`edit ${label}`, () => s.mailbox.getDelivery(s.delivery(label))?.delivery.text);
  }
  await s.look("references", "light");
  s.close();
}

async function limits(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "file-limits");
  await s.open("none");
  const ten = Array.from({ length: 10 }, (_, index) => s.source(`file-${index}.txt`));
  await s.send("ten", { sourcePaths: ten }, "none");
  await s.send("other", {}, "none");
  await s.send("eleven", { sourcePaths: [...ten, ten[0] ?? ""] });
  const ids = s.mailbox.getDelivery(s.delivery("ten"))?.managedAttachments.map(({ id }) => id) ?? [];
  const drafts = await s.effect("prepare", (mailbox) => mailbox.prepareAttachments(ten.slice(0, 2)), "none");
  const [one = "", two = ""] = s.keepFiles(drafts);
  const save = (label: string, keep: string[], added: string[], editId?: string) =>
    s.effect(`save ${label}`, (mailbox) =>
      mailbox.updateQueuedMessage("alpha", s.delivery("ten"), "Text", keep, added, editId),
    );
  await save("eleven", ids, [one]);
  await save("ten", ids.slice(1), [one]);
  await s.send("draft and ten paths", { draftIds: [two], sourcePaths: ten });
  await s.act("begin", () => s.mailbox.beginQueueEdit("alpha", s.delivery("other"), "edit-1"));
  await s.act("own", () => s.mailbox.retainQueueEditAttachments("alpha", s.delivery("other"), "edit-1", [two]));
  await s.send("owned draft", { draftIds: [two] });
  const voice = await s.draft("voice.wav", "RIFF", "audio/wav", { voiceRecording: true });
  await s.act("own voice", () => s.mailbox.retainQueueEditAttachments("alpha", s.delivery("other"), "edit-1", [voice]));
  await s.send("owned voice", { voiceRecordingDraftId: voice });
  await s.send("unknown voice", { voiceRecordingDraftId: "nothing" });
  await s.effect("commit owned draft", (mailbox) =>
    mailbox.commitChannelAttachments({
      channelId: "channel-1",
      messageId: "00000000-0000-4000-8000-000000000005",
      text: "Copy",
      draftIds: [two],
    }),
  );
  await save("owned draft", [], [two]);
  await save("unknown edit", [], [two], "edit-1");
  const retain = (label: string, agentId: string, alias: string) =>
    s.act(`retain ${label}`, () => s.mailbox.retainQueueEditAttachments(agentId, s.delivery(alias), "edit-1", [two]));
  await retain("of another agent", "beta", "other");
  await retain("of a message without edit", "alpha", "ten");
  const third = await s.draft("third.txt");
  await s.effect("save only a file", (mailbox) =>
    mailbox.updateQueuedMessage("alpha", s.delivery("ten"), " ", [], [third]),
  );
  await s.effect("save nothing", (mailbox) => mailbox.updateQueuedMessage("alpha", s.delivery("ten"), " ", [], []));
  await s.effect("start", (mailbox) => mailbox.markStarting(s.delivery("ten")));
  await retain("of a started message", "alpha", "ten");
  await s.effect("discard owned", (mailbox) => mailbox.discardDraft(two));
  await s.look("end", "light");
  s.close();
}

async function otherSenders(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "other-senders");
  await s.open("none");
  const member = { id: "member-1", name: "Zoë" };
  for (const [label, sender] of Object.entries({ user: USER, agent: agent("beta"), routine: routine("run-1") })) {
    await s.send(label, { sender, senderMember: member }, "none");
    await s.effect(`save ${label}`, (mailbox) =>
      mailbox.updateQueuedMessage("alpha", s.delivery(label), "Changed", [], [], undefined, { id: "m", name: "José" }),
    );
    await s.effect(`save ${label} without person`, (mailbox) =>
      mailbox.updateQueuedMessage("alpha", s.delivery(label), "Changed again", [], []),
    );
  }
  await s.look("end", "light");
  s.close();
}
