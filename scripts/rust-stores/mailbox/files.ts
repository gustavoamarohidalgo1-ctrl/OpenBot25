import { closeSync, mkdirSync, openSync, rmSync, symlinkSync, truncateSync, writeFileSync } from "node:fs";
import { open } from "node:fs/promises";
import { join } from "node:path";
import { unordered } from "../recorder";
import { agent, type Part, PNG, Session } from "./session";

const MEGABYTE = 1024 * 1024;
const WAV = Buffer.from("RIFF\u0000\u0000\u0000\u0000WAVEfmt ");

export const files: Part = async (context) => {
  const s = new Session(context, "files");
  await s.open("none");
  await drafts(s);
  await sentFiles(s);
  await generated(s);
  await staged(s);
  await storedFiles(s);
  await s.reopen();
  await everyFile(s, "reopened");
  s.close();
  await expired(context);
  await limits(context);
};

export async function everyFile(s: Session, label: string): Promise<void> {
  await s.step(`${label} every file`, async () => {
    const shown = [];
    for (const [name, id] of s.files)
      shown.push({
        file: name,
        resolved: await s.run(s.mailbox.resolveAttachment(id)),
        draft: await s.run(s.mailbox.draftFile(id)),
        name: s.mailbox.draftName(id),
        sha256: s.mailbox.attachmentSha256(id),
        path: s.mailbox.attachmentPath(id),
      });
    return s.newAnswers(shown);
  });
  await s.step(`${label} known files`, async () => {
    const ids = new Set([...s.files.values(), "unknown"]);
    return {
      sizes: unordered([...s.mailbox.knownAttachmentSizes(ids)]),
      paths: unordered([...s.mailbox.attachmentPaths(ids)]),
      none: s.mailbox.attachmentPaths(new Set()),
      exported: unordered(await s.run(s.mailbox.listExportAttachments())),
    };
  });
  await s.tree(label);
}

async function drafts(s: Session): Promise<void> {
  const prepare = async (
    label: string,
    paths: string[],
    data: { name: string; mimeType: string; bytes: Uint8Array }[] = [],
  ) =>
    s.keepFiles(
      await s.effect(`prepare ${label}`, (mailbox) => mailbox.prepareImportedAttachments(paths, data), "none"),
    );
  const bytes = Buffer.from("Datos é🚀");
  s.keepFiles(
    await s.effect("prepare path", (mailbox) => mailbox.prepareAttachments([s.source("plan é.md", "# Plan")])),
  );
  await prepare("nothing", []);
  await prepare("decomposed name", [s.source("cafe\u0301.txt", "nfd")]);
  await prepare("empty file", [s.source("empty.txt", "")]);
  await prepare("folder", [s.folder]);
  await prepare("missing after good", [s.source("good.txt"), join(s.folder, "missing.txt")]);
  await prepare("unknown type", [s.source("tool.exe", "MZ")]);
  const link = join(s.folder, "sources", "link.txt");
  symlinkSync(s.source("target.txt"), link);
  await prepare("link", [link]);
  await prepare(
    "eleven",
    Array.from({ length: 11 }, () => link),
  );
  await prepare("data", [], [{ name: "notes é.txt", mimeType: "text/plain", bytes }]);
  await prepare("data without name", [], [{ name: "", mimeType: "image/png", bytes: PNG }]);
  await prepare("data with folder name", [], [{ name: "../../up/evil.txt", mimeType: "text/plain", bytes }]);
  await prepare("data with bad letters", [], [{ name: 'a:b*c?"<>|\\d\n.txt', mimeType: "text/plain", bytes }]);
  await prepare("data with long name", [], [{ name: `${"é".repeat(300)}.txt`, mimeType: "text/plain", bytes }]);
  await prepare("data with half emoji", [], [{ name: "half \ud83d.txt", mimeType: "text/plain", bytes }]);
  await prepare("empty data", [], [{ name: "none.txt", mimeType: "text/plain", bytes: new Uint8Array() }]);
  await prepare("wrong type", [], [{ name: "picture.jpg", mimeType: "application/pdf", bytes: PNG }]);
  await prepare("no extension", [], [{ name: "picture", mimeType: "image/png", bytes: PNG }]);
  await prepare("drawing", [], [{ name: "drawing.svg", mimeType: "image/svg+xml", bytes: Buffer.from("<svg/>") }]);
  await prepare("good and empty data", [link], [{ name: "x.txt", mimeType: "text/plain", bytes: new Uint8Array() }]);
  await s.rows("drafts");
  await everyFile(s, "drafts");
  const image = await s.draft("keep.png", PNG, "image/png");
  const keep = (label: string, id: string, types: string[]) =>
    s.effect(`keep ${label}`, (mailbox) => mailbox.keepDraft(id, new Set(types)));
  await keep("unknown", "unknown", ["image/png"]);
  await keep("type", image, ["image/jpeg"]);
  const kept = await keep("image", image, ["image/png"]);
  if (kept && typeof kept === "object") s.keepFiles([kept]);
  await keep("again", image, ["image/png"]);
  const lost = await s.draft("lost.txt");
  rmSync((await s.run(s.mailbox.draftFile(lost)))?.path ?? "", { force: true });
  await keep("lost", lost, ["text/plain"]);
  await s.effect("discard", (mailbox) => mailbox.discardDraft(lost));
  await s.effect("discard again", (mailbox) => mailbox.discardDraft(lost));
}

async function sentFiles(s: Session): Promise<void> {
  const same = [await s.draft("same.txt", "1"), await s.draft("same.txt", "2"), await s.draft("SAME.TXT", "3")];
  await s.send("same names", { draftIds: same, sourcePaths: [s.source("same.txt", "4")], text: "" });
  await s.send("same names again", { draftIds: same });
  await s.send("draft twice", { draftIds: [s.files.get("plan é.md 0") ?? "", s.files.get("plan é.md 0") ?? ""] });
  const voice = await s.draft("voice.wav", WAV, "audio/wav", { voiceRecording: true });
  const odd = await s.draft("voice.webm", "webm", "audio/webm;codecs=opus", { voiceRecording: true });
  const text = await s.draft("plain.txt");
  await s.send("voice not audio", { voiceRecordingDraftId: text });
  await s.send("voice of agent", { voiceRecordingDraftId: voice, sender: agent("beta") });
  await s.send("voice as file", { voiceRecordingDraftId: voice, draftIds: [voice] });
  await s.send("voice", { voiceRecordingDraftId: voice, draftIds: [text], text: "Transcript é" }, "full");
  await s.send("odd voice", { voiceRecordingDraftId: odd, text: "Odd" });
  await s.send("folder", { sourcePaths: [s.folder] });
  s.keepStoredFiles();
  await everyFile(s, "sent");
  const verify = (label: string, alias: string) =>
    s.effect(`verify ${label}`, (mailbox) => mailbox.verifyDeliveryAttachments(s.delivery(alias)), "none");
  await verify("same", "same names");
  const [first] = s.mailbox.getDelivery(s.delivery("same names"))?.managedAttachments ?? [];
  if (first) writeFileSync(first.path, "9");
  await verify("changed", "same names");
  if (first) writeFileSync(first.path, "longer");
  await verify("longer", "same names");
  if (first) rmSync(first.path);
  await verify("missing", "same names");
  await everyFile(s, "changed");
}

async function generated(s: Session): Promise<void> {
  type Input = Parameters<typeof s.mailbox.storeGeneratedAttachment>[0];
  const store = async (label: string, input: Input) => {
    const saved = await s.effect(`generate ${label}`, (mailbox) => mailbox.storeGeneratedAttachment(input));
    if (saved) s.keepFiles([saved]);
  };
  await store("nothing", {});
  await store("both", { bytes: PNG, sourcePath: s.source("made.png", PNG) });
  await store("bytes", { bytes: PNG });
  await store("video", {
    bytes: Buffer.from("video"),
    kind: "video",
    ownerAgentId: "alpha",
    ownerThreadId: "thread-1",
  });
  await store("path", { sourcePath: s.source("made é.png", PNG), ownerAgentId: "beta", ownerThreadId: null });
  await store("named", { bytes: PNG, name: "  final/../é.png ", mimeType: "image/webp", ownerAgentId: "alpha" });
  await store("empty bytes", { bytes: new Uint8Array(), name: "empty.png" });
  await store("missing path", { sourcePath: join(s.folder, "none.png") });
  await store("text", { bytes: Buffer.from("a,b"), name: "table.csv", mimeType: "text/csv" });
  await everyFile(s, "generated");
}

async function staged(s: Session): Promise<void> {
  const stage = async (label: string, names: readonly string[], content: string | Uint8Array = PNG) => {
    const sources = await Promise.all(
      names.map(async (name) => {
        const path = s.source(name, content);
        return { path, handle: await open(path, "r") };
      }),
    );
    try {
      return s.keepFiles(
        await s.effect(`stage ${label}`, (mailbox) =>
          mailbox.stageGeneratedAttachments({ sources, ownerAgentId: "alpha", ownerThreadId: "thread-1" }),
        ),
      );
    } finally {
      await Promise.all(sources.map(({ handle }) => handle.close()));
    }
  };
  await stage("none", []);
  await stage(
    "eleven",
    Array.from({ length: 11 }, (_, index) => `many-${index}.png`),
  );
  await stage("empty", ["void.png"], "");
  const two = await stage("two", ["st é.png", "other.png"]);
  await everyFile(s, "staged");
  await s.effect("discard staged", (mailbox) => mailbox.discardStagedGeneratedAttachments([two[1] ?? "", "unknown"]));
  await s.effect("discard staged again", (mailbox) => mailbox.discardStagedGeneratedAttachments([two[1] ?? ""]));
  await s.tree("discarded staged");
  const persist = (label: string, ids: readonly string[], write: () => string) =>
    s.act(`persist ${label}`, () => s.mailbox.persistGeneratedAttachmentsWith(ids, "attachment.kept", write));
  await persist("none", [], () => "written");
  await persist("unknown", ["unknown"], () => "written");
  await persist("write fails", two.slice(0, 1), () => {
    throw new Error("The caller failed é.");
  });
  await persist("one", two.slice(0, 1), () => "written");
  await persist("again", two.slice(0, 1), () => "written");
  const bytes = await s.effect("stage bytes", (mailbox) =>
    mailbox.stageGeneratedBytes({ bytes: PNG, name: "bytes.png", mimeType: "image/png", ownerThreadId: null }),
  );
  const copy = await s.effect("stage copy", (mailbox) =>
    mailbox.stageGeneratedCopy({
      sourcePath: s.source("copy.png", PNG),
      name: "copied.png",
      mimeType: "image/png",
      ownerAgentId: "beta",
      ownerThreadId: "thread-2",
    }),
  );
  const ids = [bytes?.id ?? "", copy?.id ?? ""];
  s.keepFiles([bytes, copy].filter((file) => file !== null));
  const at = "2026-03-04T05:06:07.000Z";
  const snapshot = {
    agentId: "alpha",
    threadId: "thread-alpha",
    activeTurnId: "alpha-1",
    revision: 0,
    messages: [
      { id: "said-1", author: "assistant" as const, text: "Before", createdAt: at, status: "completed" as const },
      {
        id: "said-2",
        author: "assistant" as const,
        text: "Two pictures é",
        createdAt: at,
        status: "completed" as const,
        attachments: [bytes, copy].filter((file) => file !== null),
      },
    ],
  };
  const withConversation = (label: string, attachmentIds: string[], threadId: string | null = "thread-alpha") =>
    s.act(`persist conversation ${label}`, () =>
      s.mailbox.persistGeneratedAttachmentsWithConversation(
        { ...snapshot, threadId },
        "conversation.updated",
        { reason: "é" },
        attachmentIds,
      ),
    );
  await withConversation("of unknown agent", ids);
  await s.act("save agents", () => s.saveAgents());
  await withConversation("unknown", ["unknown"]);
  s.reject("projection_thread_messages", "INSERT");
  await withConversation("refused", ids);
  s.accept();
  await withConversation("without thread", ids.slice(0, 1), null);
  await withConversation("with thread", ids.slice(1));
  await withConversation("again", ids);
  await s.step("thread messages", () =>
    s.database.connection.prepare("SELECT * FROM projection_thread_messages ORDER BY rowid").all(),
  );
  await everyFile(s, "persisted");
}

async function storedFiles(s: Session): Promise<void> {
  const remove = (label: string, id: string) =>
    s.effect(`delete file ${label}`, (mailbox) => mailbox.deleteStoredFile(id));
  const list = s.mailbox.listStoredFiles();
  const sent = list.find(({ source, attachment }) => source === "attachment" && attachment.name === "plain.txt");
  const recording = list.find(({ attachment }) => attachment.name === "voice.wav");
  const made = list.find(({ source, agentId }) => source === "generated" && agentId === "beta");
  await remove("unknown", "unknown");
  await remove("sent", sent?.attachment.id ?? "");
  await remove("sent again", sent?.attachment.id ?? "");
  await remove("recording", recording?.attachment.id ?? "");
  await remove("made", made?.attachment.id ?? "");
  await s.effect("verify deleted", (mailbox) => mailbox.verifyDeliveryAttachments(s.delivery("voice")), "full");
  await everyFile(s, "deleted");
}

async function expired(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "expired");
  await s.open("none");
  const keep = { preserveOnRestart: true };
  await s.draft("lost on restart.txt");
  await s.draft("old.txt", "old", "text/plain", keep);
  await s.draft("odd date.txt", "odd", "text/plain", keep);
  await s.draft("young.txt", "young", "text/plain", keep);
  await s.draft("owned.txt", "owned", "text/plain", keep);
  const age = (name: string, date: string) =>
    s.database.connection
      .prepare(
        "UPDATE projection_attachments SET metadata_json = json_set(metadata_json, '$.createdAt', ?), created_at = ? WHERE name = ?",
      )
      .run(date, date, name);
  const now = Date.now();
  const HOUR = 3_600_000;
  const day = (hours: number) => new Date(now - hours * HOUR).toISOString();
  await s.effect("sweep nothing", (mailbox) => mailbox.sweepExpiredDrafts());
  await s.send("edited");
  await s.act("own", () => {
    s.mailbox.beginQueueEdit("alpha", s.delivery("edited"), "edit-1");
    s.mailbox.retainQueueEditAttachments("alpha", s.delivery("edited"), "edit-1", [[...s.files.values()][4] ?? ""]);
  });
  await s.step("age while open", () => {
    age("old.txt", "2020-01-01T00:00:00.000Z");
    age("owned.txt", "2020-01-01T00:00:00.000Z");
    s.mailbox.restorePersistedState();
  });
  await s.effect("sweep", (mailbox) => mailbox.sweepExpiredDrafts());
  await s.tree("swept");
  const slow = await s.draft("in use.txt", "in use", "text/plain", keep);
  await s.act("sweep while in use", async () => {
    age("in use.txt", "2020-01-01T00:00:00.000Z");
    s.mailbox.restorePersistedState();
    const sending = s.run(s.mailbox.enqueue(s.input("uses draft", { draftIds: [slow] })));
    await s.run(s.mailbox.sweepExpiredDrafts());
    return sending;
  });
  await s.tree("sent in use");
  await s.draft("old again.txt", "old", "text/plain", keep);
  await s.reopen("restart", () => {
    age("old again.txt", day(25));
    age("young.txt", day(23));
    age("odd date.txt", "not a date");
  });
  await s.tree("restart");
  await s.step("names", () => [...s.files.values()].map((id) => s.mailbox.draftName(id)));
  mkdirSync(join(s.folder, "attachment-drafts", "stray"), { recursive: true });
  await s.reopen("restart with stray");
  await s.tree("restart with stray");
  s.close();
}

async function limits(context: Parameters<Part>[0]): Promise<void> {
  const s = new Session(context, "limits");
  await s.open("none");
  const sparse = (name: string, size: number) => {
    const path = s.source(name, "");
    closeSync(openSync(path, "a"));
    truncateSync(path, size);
    return path;
  };
  const prepare = (label: string, paths: string[]) =>
    s.effect(`prepare ${label}`, (mailbox) => mailbox.prepareAttachments(paths), "none");
  await prepare("over file limit", [sparse("big é.txt", 100 * MEGABYTE + 1)]);
  await prepare(
    "over total limit",
    ["a", "b", "c"].map((name) => sparse(`${name}.txt`, 90 * MEGABYTE)),
  );
  await s.effect("generate over limit", (mailbox) =>
    mailbox.storeGeneratedAttachment({ sourcePath: join(s.folder, "sources", "big é.txt") }),
  );
  await s.tree("over limit");
  const ten = Array.from({ length: 10 }, (_, index) => s.source(`ten-${index}.txt`));
  for (let round = 0; round < 5; round += 1) await prepare(`ten ${round}`, ten);
  await prepare("over draft limit", ten.slice(0, 1));
  await s.step("prepared", () =>
    s.database.connection.prepare("SELECT count(*) AS count FROM projection_attachments").all(),
  );
  await s.reopen("after drafts");
  await s.tree("after drafts");
  s.close();
}
