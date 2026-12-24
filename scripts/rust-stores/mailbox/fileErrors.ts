import { createHash } from "node:crypto";
import { chmodSync, mkdirSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { open } from "node:fs/promises";
import { dirname, join } from "node:path";
import { everyFile } from "./files";
import { AT, deliveryRow, fileRow, legacyState, messageRow, writeLegacy } from "./legacy";
import { agent, type Part, PNG, readOnly, Session, USER } from "./session";

const SHA = createHash("sha256").update("same").digest("hex");
const WAV = Buffer.from("RIFF\u0000\u0000\u0000\u0000WAVEfmt ");

export const fileErrors: Part = async (context) => {
  await copies(context);
  await blockedFolders(context);
  await failedUndo(context);
  await stages(context);
  await missingFiles(context);
  await sharedPaths(context);
};

async function copies(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "failed-copies");
  await s.open("none");
  const lose = async (id: string) => rmSync((await s.run(s.mailbox.draftFile(id)))?.path ?? "", { force: true });
  const voice = await s.draft("voice.wav", WAV, "audio/wav", { voiceRecording: true });
  const good = await s.draft("good.txt");
  const lost = await s.draft("lost.txt");
  await s.send("edited", {}, "none");
  await lose(voice);
  await lose(lost);
  await s.send("lost voice", { voiceRecordingDraftId: voice, draftIds: [good], idempotencyKey: "voice" }, "full");
  await s.tree("lost voice");
  await s.send("lost voice alone", { voiceRecordingDraftId: voice });
  await s.send("lost draft", { draftIds: [good, lost] }, "full");
  await s.tree("lost draft");
  await s.effect("commit lost draft", (mailbox) =>
    mailbox.commitChannelAttachments({
      channelId: "channel-1",
      messageId: "00000000-0000-4000-8000-000000000002",
      text: "Copy",
      draftIds: [good, lost],
    }),
  );
  await s.effect(
    "save lost draft",
    (mailbox) => mailbox.updateQueuedMessage("alpha", s.delivery("edited"), "Lost", [], [good, lost]),
    "full",
  );
  await s.tree("save lost draft");
  await s.send("good after all", { draftIds: [good] }, "full");
  await everyFile(s, "good after all");
  s.close();
}

async function blockedFolders(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "blocked-folders");
  await s.open("none");
  const transfers = join(s.shared, "Transfers");
  const draftFolder = join(s.folder, "attachment-drafts");
  const [one, two, three, four] = [
    await s.draft("one.txt"),
    await s.draft("two.txt"),
    await s.draft("three.txt"),
    await s.draft("four.txt"),
  ];
  await s.send("edited", {}, "none");
  await s.send("sent", { draftIds: [await s.draft("sent.txt")] }, "none");
  await s.finish("sent", "alpha-1");
  await s.tree("before");
  await readOnly(transfers, async () => {
    await s.send("without copy", { draftIds: [one] });
    await s.effect("generate without folder", (mailbox) => mailbox.storeGeneratedAttachment({ bytes: PNG }));
    await s.effect("stage without folder", (mailbox) =>
      mailbox.stageGeneratedBytes({ bytes: PNG, name: "x.png", mimeType: "image/png" }),
    );
    await s.effect("keep draft without folder", (mailbox) => mailbox.keepDraft(one, new Set(["text/plain"])));
    await s.effect("delete without right", (mailbox) => mailbox.deleteShownMessage("alpha", s.delivery("sent")));
  });
  await s.tree("transfers blocked");
  await readOnly(draftFolder, async () => {
    await s.effect("prepare without folder", (mailbox) => mailbox.prepareAttachments([s.source("late.txt")]));
    await s.effect("discard without right", (mailbox) => mailbox.discardDraft(one));
    await s.send("sent without cleanup", { draftIds: [two] });
    await s.effect("saved without cleanup", (mailbox) =>
      mailbox.updateQueuedMessage("alpha", s.delivery("edited"), "Saved", [], [three]),
    );
    await s.effect("commit without cleanup", (mailbox) =>
      mailbox.commitChannelAttachments({
        channelId: "channel-1",
        messageId: "00000000-0000-4000-8000-000000000003",
        text: "Copy",
        draftIds: [four],
      }),
    );
  });
  await s.look("drafts blocked");
  await s.tree("drafts blocked");
  await s.reopen();
  await s.tree("reopened");
  s.close();
}

async function failedUndo(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "failed-undo");
  await s.open("none");
  const transfers = join(s.shared, "Transfers");
  const draftFolder = join(s.folder, "attachment-drafts");
  const [one, two, three] = [await s.draft("one.txt"), await s.draft("two.txt"), await s.draft("three.txt")];
  await s.send("edited", {}, "none");
  const blockOnWrite = async (label: string, folder: string, run: () => unknown) => {
    const mode = statSync(folder).mode & 0o777;
    s.rejectAfter("orchestration_events", "INSERT", () => chmodSync(folder, 0o500));
    await s.act(label, run, "full");
    chmodSync(folder, mode);
    s.accept();
    await s.tree(label);
  };
  await blockOnWrite("send", transfers, () => s.run(s.mailbox.enqueue(s.input("lost", { draftIds: [one] }))));
  await blockOnWrite("commit", transfers, () =>
    s.run(
      s.mailbox.commitChannelAttachments({
        channelId: "channel-1",
        messageId: "00000000-0000-4000-8000-000000000004",
        text: "Copy",
        draftIds: [two],
      }),
    ),
  );
  await blockOnWrite("save", transfers, () =>
    s.run(s.mailbox.updateQueuedMessage("alpha", s.delivery("edited"), "Lost", [], [three])),
  );
  await blockOnWrite("prepare", draftFolder, () => s.run(s.mailbox.prepareAttachments([s.source("late.txt")])));
  await blockOnWrite("generate", transfers, () => s.run(s.mailbox.storeGeneratedAttachment({ bytes: PNG })));
  await s.send("sent after all", { draftIds: [one, two] }, "full");
  await s.tree("sent after all");
  s.close();
}

async function stages(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "failed-stages");
  await s.open("none");
  const stage = async (label: string, names: string[], close: boolean) => {
    const sources = await Promise.all(
      names.map(async (name) => {
        const path = s.source(name, PNG);
        return { path, handle: await open(path, "r") };
      }),
    );
    if (close) await sources.at(-1)?.handle.close();
    const saved = await s.act(label, () => s.run(s.mailbox.stageGeneratedAttachments({ sources })));
    s.keepFiles(saved);
    if (!close) await sources.at(-1)?.handle.close();
    await Promise.all(sources.slice(0, -1).map(({ handle }) => handle.close()));
  };
  await stage("closed source", ["first.png", "closed.png"], true);
  await stage("good", ["first.png", "second.png"], false);
  const [first = "", second = ""] = [...s.files.values()];
  await s.tree("staged");
  await readOnly(join(s.shared, "Transfers"), () =>
    s.effect("discard without right", (mailbox) => mailbox.discardStagedGeneratedAttachments([first])),
  );
  await s.tree("discard without right");
  rmSync(s.mailbox.attachmentPath(second) ?? "");
  await s.act("persist without file", () =>
    s.mailbox.persistGeneratedAttachmentsWith([second], "attachment.kept", () => "kept"),
  );
  await s.effect("discard persisted", (mailbox) => mailbox.discardStagedGeneratedAttachments([second]));
  await everyFile(s, "persisted");
  await s.effect("copy of missing file", (mailbox) =>
    mailbox.stageGeneratedCopy({
      sourcePath: join(s.folder, "none.png"),
      name: "none.png",
      mimeType: "image/png",
      ownerAgentId: "alpha",
      ownerThreadId: "thread-1",
    }),
  );
  await s.effect("empty name", (mailbox) =>
    mailbox.stageGeneratedBytes({ bytes: PNG, name: "", mimeType: "image/png" }),
  );
  s.close();
}

async function missingFiles(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "missing-files");
  await s.open("none");
  for (const name of ["missing.txt", "changed.txt", "linked.txt", "folder.txt", "deleted.txt", "kept.txt"])
    await s.send(name, { draftIds: [await s.draft(name)] }, "none");
  const voice = await s.draft("voice.wav", WAV, "audio/wav", { voiceRecording: true });
  await s.send("voice", { voiceRecordingDraftId: voice }, "none");
  await s.effect("generate", (mailbox) => mailbox.storeGeneratedAttachment({ bytes: PNG, name: "made.png" }), "none");
  await s.effect(
    "generate lost",
    (mailbox) => mailbox.storeGeneratedAttachment({ bytes: PNG, name: "lost.png" }),
    "none",
  );
  s.keepStoredFiles();
  await everyFile(s, "sent");
  const byName = new Map(s.mailbox.listStoredFiles().map(({ attachment }) => [attachment.name, attachment.id]));
  const id = (name: string) => byName.get(name) ?? "";
  const path = (name: string) => s.mailbox.attachmentPath(id(name)) ?? "";
  rmSync(path("missing.txt"));
  rmSync(path("lost.png"));
  writeFileSync(path("changed.txt"), "Content of CHANGED.txt");
  const linked = path("linked.txt");
  rmSync(linked);
  symlinkSync(s.source("linked.txt"), linked);
  const folder = path("folder.txt");
  rmSync(folder);
  mkdirSync(folder);
  await everyFile(s, "changed");
  for (const name of ["missing.txt", "linked.txt", "folder.txt", "deleted.txt", "voice.wav", "made.png", "lost.png"]) {
    await s.effect(`delete ${name}`, (mailbox) => mailbox.deleteStoredFile(id(name)));
    await s.effect(`delete ${name} again`, (mailbox) => mailbox.deleteStoredFile(id(name)));
  }
  await everyFile(s, "deleted");
  await s.effect("verify deleted", (mailbox) => mailbox.verifyDeliveryAttachments(s.delivery("deleted.txt")));
  await s.finish("deleted.txt", "alpha-1");
  await s.finish("changed.txt", "alpha-2");
  await s.effect("delete message with deleted file", (mailbox) =>
    mailbox.deleteShownMessages("alpha", [s.delivery("deleted.txt"), s.delivery("changed.txt")]),
  );
  await s.tree("messages deleted");
  await s.reopen();
  await everyFile(s, "reopened");
  s.close();
}

async function sharedPaths(context: Parameters<Part>[0]): Promise<void> {
  const variants = {
    file: (s: Session) => s.effect("delete shared", (mailbox) => mailbox.deleteStoredFile("same")),
    "own file": (s: Session) => s.effect("delete own", (mailbox) => mailbox.deleteStoredFile("own")),
    outside: (s: Session) => s.effect("delete outside", (mailbox) => mailbox.deleteStoredFile("outside")),
    messages: (s: Session) =>
      s.effect("delete messages", (mailbox) => mailbox.deleteShownMessages("alpha", ["d1", "d2", "d4", "d10"])),
    "one message": (s: Session) => s.effect("delete one", (mailbox) => mailbox.deleteShownMessages("alpha", ["d1"])),
    task: (s: Session) => s.effect("delete task", (mailbox) => mailbox.deleteTaskMessages("alpha", "task-1")),
    "task of other agent": (s: Session) =>
      s.effect("delete task of beta", (mailbox) => mailbox.deleteTaskMessages("beta", "task-1")),
    agent: (s: Session) => s.effect("delete agent", (mailbox) => mailbox.deleteAgentData("alpha", ["thread-other"])),
    "other agent": (s: Session) => s.effect("delete other agent", (mailbox) => mailbox.deleteAgentData("beta")),
    channel: (s: Session) =>
      s.effect("delete channel", (mailbox) => mailbox.deleteChannelData("channel-1", ["thread-channel"])),
    copies: (s: Session) =>
      s.effect("delete copies", (mailbox) => mailbox.deleteChannelMessageCopies("channel-1", ["m6"])),
  };
  for (const [name, remove] of Object.entries(variants)) {
    const s = new Session(context, `paths ${name}`, true);
    const file = (path: string, content = "same") => {
      const full = join(s.shared, "Transfers", path);
      mkdirSync(dirname(full), { recursive: true, mode: 0o700 });
      writeFileSync(full, content);
      chmodSync(full, 0o600);
      return { path: full, size: content.length, sha256: SHA };
    };
    const outside = { path: s.source("outside.txt", "same"), sha256: SHA };
    const shared = file("m1/shared.txt");
    const done = { status: "completed" };
    writeLegacy(
      s,
      legacyState({
        messages: [
          messageRow("m1", { attachments: [fileRow("same", shared), fileRow("own", file("m1/own.txt"))] }),
          messageRow("m2", { attachments: [fileRow("second", shared), fileRow("outside", outside)] }),
          messageRow("m3", { attachments: [fileRow("other", file("m3/other.txt"))], taskId: "task-1" }),
          messageRow("m4", { voiceRecording: fileRow("voice", file("m4/voice.wav")) }),
          messageRow("m5", { sender: agent("beta"), taskId: "task-1", senderTaskId: "task-1" }),
          messageRow("m6", { channelId: "channel-1", attachments: [fileRow("copied", file("m6/copied.txt"))] }),
          messageRow("m7", { sender: agent("alpha"), senderTaskId: "task-1" }),
          messageRow("m9", { sender: agent("alpha"), taskId: "task-1", expectsReply: false }),
          messageRow("m10", { attachments: [fileRow("third", shared)] }),
          messageRow("m8", { sender: agent("beta"), senderTaskId: "task-1" }),
        ],
        deliveries: [
          deliveryRow("d1", "m1", done),
          deliveryRow("d2", "m2", done),
          deliveryRow("d3", "m3", done),
          deliveryRow("d4", "m4", done),
          deliveryRow("d5", "m5", done),
          deliveryRow("d7", "m7", { ...done, recipientAgentId: "beta" }),
          deliveryRow("d8", "m8", { ...done, recipientAgentId: "gamma" }),
          deliveryRow("d6", "m9", done),
          deliveryRow("d10", "m10", done),
          deliveryRow("d9", "m2", { ...done, recipientAgentId: "beta" }),
        ],
        generatedAttachments: [
          fileRow("same path", { ...shared, ownerAgentId: "alpha" }),
          fileRow("unmanaged", { ...outside, ownerAgentId: "alpha" }),
          fileRow("managed", { ...file("generated/g1/made.txt"), ownerAgentId: "alpha", ownerThreadId: "thread-1" }),
          fileRow("path of voice", { ...file("m4/voice.wav"), ownerAgentId: "beta" }),
          fileRow("no thread", { ...file("generated/g4/made.txt"), ownerAgentId: "alpha", ownerThreadId: "" }),
          fileRow("channel", { ...file("generated/g2/made.txt"), ownerThreadId: "thread-channel" }),
          fileRow("channel outside", { ...outside, ownerThreadId: "thread-channel" }),
          fileRow("other thread", {
            ...file("generated/g3/made.txt"),
            ownerAgentId: "beta",
            ownerThreadId: "thread-other",
          }),
        ],
        pausedAgentIds: ["beta", "alpha", "gamma"],
        idempotency: { one: "m1", two: "m2", three: "gone" },
        reactions: [
          { agentId: "alpha", messageId: "m1", emoji: "👍", updatedAt: AT },
          { agentId: "alpha", messageId: "d1", emoji: "👍", actor: agent("beta"), updatedAt: AT },
          { agentId: "beta", messageId: "m2", emoji: "🎉", actor: USER, updatedAt: AT },
        ],
      }),
    );
    for (let index = 1; index <= 10; index += 1) {
      s.messages.set(`m${index}`, `m${index}`);
      s.deliveries.set(`d${index}`, `d${index}`);
    }
    s.tasks.add("task-1");
    s.channels.add("channel-1");
    for (const key of ["one", "two", "three"]) s.keys.add(key);
    await s.open(name === "file" ? "full" : "none");
    await s.look("before", "light");
    await s.rows("before");
    await s.tree("before");
    s.keepStoredFiles();
    await remove(s);
    await everyFile(s, "after");
    await s.send("next");
    await s.reopen("reopen", () => {}, "light");
    s.close();
  }
}
