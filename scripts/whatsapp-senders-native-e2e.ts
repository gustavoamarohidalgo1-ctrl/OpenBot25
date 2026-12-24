import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { MESSAGING_LIMITS } from "@openbot/contracts/ipc";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import {
  answersEveryMessage,
  isReadOnlyChat,
  WhatsAppPairingRequests,
  type WhatsAppSenderRules,
  whatsAppNumberForms,
} from "../src/backend/messaging/whatsapp/whatsapp-senders";
import { nativeAdapter } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const whatsAppNumberFormsNative = nativeAdapter("messaging/whatsapp/whatsapp-senders").required.whatsAppNumberFormsNative;

const answersEveryMessageNative = (rules: WhatsAppSenderRules, groupJid: string) =>
  nativeAdapter("messaging/whatsapp/whatsapp-senders").select("boolean", {
    op: "answersEveryMessage",
    everyMessage: [...rules.everyMessage], readOnly: [...rules.readOnly],
    groupJid,
  });
const isReadOnlyChatNative = (rules: WhatsAppSenderRules, chatJid: string) =>
  nativeAdapter("messaging/whatsapp/whatsapp-senders").select("boolean", {
    op: "isReadOnlyChat",
    readOnly: [...rules.readOnly],
    chatJid,
  });

const outDir = join(import.meta.dir, "..", ".openbot-build", "whatsapp-senders-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
  nativeUsed: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean, nativeUsed: boolean): void {
  results.push({ name, pass, nativeUsed });
}

function makeRules(over: Partial<WhatsAppSenderRules>): WhatsAppSenderRules {
  return {
    ownNumber: false,
    contacts: new Map([
      ["111", "Ada"],
      ["222", "Bob"],
    ]),
    groups: new Set(["group1@g.us", "groupro@g.us"]),
    readOnly: new Set(["groupro@g.us", "222"]),
    everyMessage: new Set(["group1@g.us", "groupro@g.us"]),
    ...over,
  };
}

type SenderFacts = {
  readonly isGroup: boolean;
  readonly chatJid: string;
  readonly authorNumber: string | null;
  readonly contactNumber: string | null;
  readonly isSelfChat: boolean;
  readonly fromMe: boolean;
};

function makeFacts(over: Partial<SenderFacts>): SenderFacts {
  return {
    isGroup: false,
    chatJid: "111@s.whatsapp.net",
    authorNumber: "111",
    contactNumber: "111",
    isSelfChat: false,
    fromMe: false,
    ...over,
  };
}

function decide(rules: WhatsAppSenderRules, { isGroup, chatJid, authorNumber, isSelfChat, fromMe }: SenderFacts) {
  const now = 1_800_000_000_000;
  const contactJid = authorNumber ? `${authorNumber}@s.whatsapp.net` : "7@lid";
  const key = {
    id: "message",
    remoteJid: isGroup ? chatJid : isSelfChat ? "500@s.whatsapp.net" : contactJid,
    ...(isGroup ? { participant: contactJid } : {}),
    fromMe: fromMe || isSelfChat,
  };
  const step = bridgeValue({
    op: "messagingDriverLogic.waInbound",
    message: { key, message: { conversation: "hello" } },
    me: { number: "500", lid: null },
    rules: {
      ownNumber: rules.ownNumber,
      contacts: [...rules.contacts.keys()],
      groups: [...rules.groups],
      readOnly: [...rules.readOnly],
      everyMessage: [...rules.everyMessage],
    },
    historyOnly: false,
    sentAtMs: now - 1000,
    now,
    resolved: { ownPostMessage: false, lids: {}, otherOpenBotPost: false },
  });
  if (!isDynamicRecord(step) || !Array.isArray(step.mutations)) throw new Error("No inbound step.");
  if (!isDynamicRecord(step.event)) return step.mutations.length ? "save" : "ignore";
  return step.event.type === "pairing" ? "pair" : "allow";
}

record(
  "sender:self-chat-allow",
  decide(makeRules({}), makeFacts({ isSelfChat: true, authorNumber: "999" })) === "allow",
  true,
);
record(
  "sender:allowed-group",
  decide(
    makeRules({}),
    makeFacts({ isGroup: true, chatJid: "group1@g.us", authorNumber: "999", contactNumber: null }),
  ) === "allow",
  true,
);
record(
  "sender:read-only-group-save",
  decide(
    makeRules({}),
    makeFacts({ isGroup: true, chatJid: "groupro@g.us", authorNumber: "999", contactNumber: null }),
  ) === "save",
  true,
);
record(
  "sender:unknown-group-ignore",
  decide(
    makeRules({}),
    makeFacts({ isGroup: true, chatJid: "other@g.us", authorNumber: "111", contactNumber: null }),
  ) === "ignore",
  true,
);
record(
  "sender:from-me-group-save",
  decide(makeRules({}), makeFacts({ isGroup: true, chatJid: "group1@g.us", fromMe: true, contactNumber: null })) ===
    "save",
  true,
);
record(
  "sender:from-me-unknown-ignore",
  decide(makeRules({}), makeFacts({ isGroup: true, chatJid: "other@g.us", fromMe: true, contactNumber: null })) ===
    "ignore",
  true,
);
record("sender:allowed-contact", decide(makeRules({}), makeFacts({})) === "allow", true);
record(
  "sender:read-only-contact-save",
  decide(makeRules({}), makeFacts({ authorNumber: "222", contactNumber: "222", chatJid: "222@s.whatsapp.net" })) ===
    "save",
  true,
);
record(
  "sender:unknown-author-pair",
  decide(makeRules({}), makeFacts({ authorNumber: "999", contactNumber: "999" })) === "pair",
  true,
);
record(
  "sender:unknown-author-own-ignore",
  decide(makeRules({ ownNumber: true }), makeFacts({ authorNumber: "999", contactNumber: "999" })) === "ignore",
  true,
);
record(
  "sender:no-author-ignore",
  decide(makeRules({}), makeFacts({ authorNumber: null, contactNumber: null })) === "ignore",
  true,
);
record(
  "sender:empty-author-ignore",
  decide(makeRules({}), makeFacts({ authorNumber: "", contactNumber: "" })) === "ignore",
  true,
);
record("sender:from-me-dm-contact-save", decide(makeRules({}), makeFacts({ fromMe: true })) === "save", true);
record(
  "sender:brazil-alternate-contact",
  decide(
    makeRules({ contacts: new Map([["551187654321", "Ada"]]) }),
    makeFacts({ authorNumber: "5511987654321", contactNumber: "5511987654321" }),
  ) === "allow",
  true,
);
record(
  "nonascii:sender-ignore",
  decide(makeRules({}), makeFacts({ isGroup: true, chatJid: "café@g.us", contactNumber: null })) === "ignore",
  true,
);
record("every:group1-true", answersEveryMessageNative(makeRules({}), "group1@g.us") === true, true);
record("every:read-only-false", answersEveryMessageNative(makeRules({}), "groupro@g.us") === false, true);
record("every:unknown-false", answersEveryMessageNative(makeRules({}), "other@g.us") === false, true);
record("every:wired", answersEveryMessage(makeRules({}), "group1@g.us") === true, true);

const roRules = makeRules({ readOnly: new Set(["groupro@g.us", "111", "551187654321"]) });
record("readonly:group-hit", isReadOnlyChatNative(roRules, "groupro@g.us") === true, true);
record("readonly:group-miss", isReadOnlyChatNative(roRules, "other@g.us") === false, true);
record("readonly:contact-hit", isReadOnlyChatNative(roRules, "111@s.whatsapp.net") === true, true);
record("readonly:contact-device-hit", isReadOnlyChatNative(roRules, "111:5@s.whatsapp.net") === true, true);
record("readonly:contact-miss", isReadOnlyChatNative(roRules, "222@s.whatsapp.net") === false, true);
record("readonly:brazil-alternate-hit", isReadOnlyChatNative(roRules, "5511987654321@s.whatsapp.net") === true, true);
record("readonly:wired", isReadOnlyChat(roRules, "111@s.whatsapp.net") === true, true);

record(
  "forms:brazil-with-nine",
  JSON.stringify(whatsAppNumberFormsNative("5511987654321")) === '["5511987654321","551187654321"]',
  true,
);
record(
  "forms:brazil-without-nine",
  JSON.stringify(whatsAppNumberFormsNative("551176543210")) === '["551176543210","5511976543210"]',
  true,
);
record(
  "forms:brazil-area-zero-plain",
  JSON.stringify(whatsAppNumberFormsNative("550198765432")) === '["550198765432"]',
  true,
);
record(
  "forms:mexico-with-one",
  JSON.stringify(whatsAppNumberFormsNative("5215512345678")) === '["5215512345678","525512345678"]',
  true,
);
record(
  "forms:mexico-without-one",
  JSON.stringify(whatsAppNumberFormsNative("525512345678")) === '["525512345678","5215512345678"]',
  true,
);
record("forms:plain", JSON.stringify(whatsAppNumberFormsNative("123456")) === '["123456"]', true);
record(
  "forms:wired-brazil",
  JSON.stringify(whatsAppNumberForms("5511987654321")) === '["5511987654321","551187654321"]',
  true,
);

const contactRules = makeRules({
  contacts: new Map([
    ["551187654321", "Ada"],
    ["525512345678", "Bob"],
    ["111", "Cid"],
  ]),
});

const isContact = (author: string) =>
  decide(contactRules, makeFacts({ authorNumber: author, contactNumber: author })) === "allow";
record("allows:brazil-alternate", isContact("5511987654321"), true);
record("allows:mexico-alternate", isContact("5215512345678"), true);
record("allows:exact", isContact("111"), true);
record("allows:miss", !isContact("999"), true);

record("unicode:forms", JSON.stringify(whatsAppNumberForms("café 😀")) === '["café 😀"]', true);
record("unicode:readonly", isReadOnlyChat(makeRules({ readOnly: new Set(["año"]) }), "año@s.whatsapp.net"), true);

function pairingName(name: string): string | undefined {
  const requests = new WhatsAppPairingRequests(() => 1000);
  requests.request("whatsapp", "111", name);
  return requests.list("whatsapp")[0]?.name;
}

record("unicode:pairing-name", pairingName("José “Año” e\u0301 😀") === "José “Año” e\u0301 😀", true);
record("unicode:pairing-name-limit", pairingName(`${"ñ".repeat(254)}😀😀`) === `${"ñ".repeat(254)}😀`, true);
record("unicode:pairing-name-half-emoji", pairingName(`${"ñ".repeat(255)}😀`) === "ñ".repeat(255), true);

{
  let now = 1000;
  const requests = new WhatsAppPairingRequests(() => now);
  const ana = requests.request("space", "sender-1", "  Ana  ");
  const again = requests.request("space", "sender-1", "  Ana  ");
  record("pairing:existing", ana?.created === true && again?.created === false && again.code === ana.code, true);
  record("pairing:name-kept", requests.list("space")[0]?.name === "  Ana  ", true);
  requests.request("space", "sender-2", "");
  record("pairing:name-fallback", requests.list("space")[1]?.name === "sender-2", true);
  record("pairing:take-missing", requests.take("space", "Z") === null, true);
  record("pairing:take", requests.take("space", ana?.code ?? "")?.senderId === "sender-1", true);
  record("pairing:taken-once", requests.take("space", ana?.code ?? "") === null, true);
  for (let index = 0; index < MESSAGING_LIMITS.pendingRequests; index += 1) requests.request("space", `more-${index}`, "x");
  record("pairing:limit", requests.list("space").length === MESSAGING_LIMITS.pendingRequests, true);
  record("pairing:full", requests.request("space", "late", "x") === null, true);
  now += 60 * 60 * 1000 + 1;
  record("pairing:expired", requests.list("space").length === 0, true);
  record("pairing:create-after-expiry", requests.request("space", "late", "x")?.created === true, true);
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  nativeUsed: results.filter((entry) => entry.nativeUsed).length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed, nativeUsed: report.nativeUsed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} whatsapp senders case(s) differ. See ${join(outDir, "report.json")}`);
}
