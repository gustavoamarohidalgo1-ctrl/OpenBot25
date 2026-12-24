import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { CRM_TEXT_FIELDS, type CrmActivity, type CrmPrivateField } from "@openbot/contracts/ipc";
import { type DynamicRecord, isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import { Effect } from "effect";
import agent from "../native/openbot-native/agent.json";
import daemon from "../native/openbot-native/daemon-events.json";
import messages from "../native/openbot-native/messages.json";
import mutations from "../native/openbot-native/mutations.json";
import protocol from "../native/openbot-native/protocol.json";
import queries from "../native/openbot-native/queries.json";
import { generationInstructions, generationSettings, toolHandling } from "../src/backend/agent/agent-catalog";

import type { CrmAgentRecord, CrmAgentValue } from "../src/backend/crm/crm-agent-view";
import type { CrmDetails } from "../src/backend/crm/crm-store";
import {
  type DaemonProfile,
  decodeDaemonFrame,
} from "../src/backend/daemon-frame";
import { readColumns } from "../src/backend/database/database-rows";
import { mutationSql, prepareMutation } from "../src/backend/database/mutation";
import { readSql } from "../src/backend/database/read-query";
import { messagingTranslationsNative } from "../src/backend/messaging/messaging-catalog";
import { decodeProcessReply } from "../src/backend/native-process-reply";
import { projectReply, nativeInlineAdapter, nativeStringFilter, requireNative } from "../src/backend/native-request";
import type { Reply } from "../src/backend/native-protocol-types";
import { workflowProjection } from "../src/backend/workflows/workflow-native";
import { checkImageInterrupt } from "./native-image-interrupt";

const TOOL_HANDLING = {
  read_video: {
    correctable: false,
    uninterruptible: false,
    abortable: true
  },
  attach_files_to_response: {
    correctable: true,
    uninterruptible: true,
    abortable: false
  },
  channel_create: {
    correctable: true,
    uninterruptible: false,
    abortable: false
  },
  other: {
    correctable: false,
    uninterruptible: false,
    abortable: false
  },
  web_search: {
    correctable: true,
    uninterruptible: false,
    abortable: true
  }
};

const crmView = nativeInlineAdapter("crm/crm-agent-view", "openbot_native_crm_agent_view_v1");
const projectActivity = nativeStringFilter("openbot_native_crm_activity_v1");

function crmActivityProjectionNative(kind: string, field: string | null, hidden: ReadonlySet<CrmPrivateField>) {
  const result = projectActivity(JSON.stringify({ kind, field, hidden: [...hidden], textFields: CRM_TEXT_FIELDS }));
  if (!result) return undefined;
  try {
    return projectReply("crmActivityProjection", JSON.parse(result));
  } catch {
    return undefined;
  }
}

function activityProjection(kind: string, field: string | null, hidden: Hidden): Reply<"crmActivityProjection"> {
  const native = crmActivityProjectionNative(kind, field, hidden);
  if (native) return native;
  throw new Error("Native operation is unavailable.");
}
function compact(record: { [key: string]: CrmAgentValue | undefined }): CrmAgentRecord {
  return requireNative(crmView<{ record: CrmAgentRecord }>({ op: "compact", record })?.record);
}
function formatCrmAmount(minor: number, currency: string): string {
  const exponent = crmCurrencyExponent(currency);
  return crmView.required.crmFormatAmountNative(minor, currency, exponent);
}
type Hidden = ReadonlySet<CrmPrivateField>;
const exponents = new Map<string, number>();
function crmCurrencyExponent(currency: string): number {
  const known = exponents.get(currency);
  if (known !== undefined) return known;
  let exponent = 2;
  try {
    exponent =
      new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions().maximumFractionDigits ?? 2;
  } catch {}
  exponents.set(currency, exponent);
  return exponent;
}
const CRM_HIDDEN = "hidden";

function crmActivityView(activity: CrmActivity, hidden: Hidden): CrmAgentRecord | null {
  const field = activity.details.field;
  const projection = activityProjection(activity.kind, isString(field) ? field : null, hidden);
  if (projection.skip) return null;
  const details: CrmDetails = { ...activity.details };
  if (projection.hideFromTo) {
    details.from = CRM_HIDDEN;
    details.to = CRM_HIDDEN;
  }
  for (const key of projection.drop) delete details[key];
  const currency = details.currency;
  if (isString(currency)) {
    for (const key of projection.amountKeys) {
      const value = details[key];
      if (isNumber(value)) details[key === "amountMinor" ? "amount" : key] = formatCrmAmount(value, currency);
    }
    if (field === "amountMinor") details.field = "amount";
    delete details.amountMinor;
    delete details.currency;
  }
  const actor = activity.actor;
  return compact({
    at: activity.createdAt,
    kind: activity.kind,
    by: actor.kind === "person" ? (actor.name ?? "owner") : actor.id,
    proposedBy: activity.proposedBy,
    ...details,
  });
}

function digest(catalog: DynamicRecord) {
  return createHash("sha256").update(JSON.stringify(catalog)).digest("hex");
}

function document(text: string | null | undefined) {
  assert.equal(typeof text, "string");
  assert.ok(text);
  const value = JSON.parse(text);
  if (typeof value === "string" || Array.isArray(value) || isDynamicRecord(value)) return value;
  throw new TypeError();
}

function checkStatements(
  symbol: "openbot_native_mutation_v1" | "openbot_native_read_query_v1",
  catalog: Record<string, { lines: string[]; arguments: object }>,
) {
  const render = nativeStringFilter(symbol);
  const checksum = digest(catalog);
  for (const [name, spec] of Object.entries(catalog)) {
    const fields = Object.keys(spec.arguments).map((slot) => `field_${slot}_á_$&`);
    const expected = spec.lines.join("\n").replace(/@\{(\d+)\}/gu, (_, slot: string) => {
      const value = fields[Number(slot)];
      assert.ok(value);
      return value;
    });
    assert.equal(render(JSON.stringify([checksum, name, fields])), expected, name);
    assert.equal(render(JSON.stringify([checksum, name, [...fields, "unexpected"]])), null);
    assert.equal(render(JSON.stringify(["old", name, fields])), null);
  }
  return Object.keys(catalog).length;
}

function checkDatabase() {
  const write = checkStatements("openbot_native_mutation_v1", mutations);
  const read = checkStatements("openbot_native_read_query_v1", queries);
  let projections = 0;
  for (const [name, rule] of Object.entries(protocol.responses)) {
    if (!("columns" in rule)) continue;
    const schema = Object.entries(rule.schema.shape);
    const values = schema.map(([key, spec], i) => ("nullable" in spec ? null : "text" in spec ? `${key} 文` : i + 0.5));
    const expected = Object.fromEntries(schema.map(([key], i) => [key, values[i]]));
    const columnOf = new Map<string, string>(Object.entries(rule.columns));
    const row = (cells: readonly unknown[]) =>
      Object.fromEntries(schema.map(([key], i) => [columnOf.get(key) ?? key, cells[i]]));
    const read = (cells: readonly unknown[]) => readColumns(row(cells), name as Parameters<typeof readColumns>[1]);
    assert.deepEqual(read(values), expected, name);
    assert.throws(() => read(values.map(() => false)), Error, name);
    projections++;
  }
  const db = new DatabaseSync(":memory:");
  try {
    db.exec("CREATE TABLE projection_channels(channel_id TEXT PRIMARY KEY, channel_json TEXT NOT NULL)");
    const upsert = prepareMutation(db, "channelStore.upsertChannels");
    const readChannel = db.prepare("SELECT channel_json FROM projection_channels WHERE channel_id = ?");
    upsert.run("a", "original");
    db.exec("BEGIN");
    upsert.run("a", "updated");
    assert.equal(readChannel.get("a")?.channel_json, "updated");
    prepareMutation(db, "channelStore.deleteChannels").run("a");
    assert.equal(readChannel.get("a"), undefined);
    db.exec("ROLLBACK");
    assert.equal(readChannel.get("a")?.channel_json, "original");
    const sql = () => mutationSql("channelStore.upsertChannels");
    assert.equal(sql(), mutations["channelStore.upsertChannels"].lines.join("\n"));
    const select = () => readSql("providerHistoryImport.storedTurnMessages", "?, ?");
    assert.equal(
      select(),
      queries["providerHistoryImport.storedTurnMessages"].lines.join("\n").replaceAll("@{0}", "?, ?"),
    );
    const row = () => readColumns({ id: "ñ", thread_id: "t", other: 1n }, "columns.decodeSessionRow.id");
    assert.deepEqual(row(), { id: "ñ", thread_id: "t" });
    assert.throws(() => readColumns({ id: "a" }, "columns.decodeSessionRow.id"));
  } finally {
    db.close();
  }
  return { write, read, projections };
}

function checkFrames() {
  const frame = nativeStringFilter("openbot_native_daemon_frame_v1");
  const checksum = digest(daemon);
  let count = 0;
  function compare(profile: DaemonProfile, input: DynamicRecord, expected: DynamicRecord | undefined) {
    const line = JSON.stringify(input);
    assert.deepEqual(document(frame(`${checksum}\n${profile}\n${line}`)), expected ?? {});
    const parse = () => decodeDaemonFrame(profile, line);
    assert.deepEqual(parse(), expected);
    count++;
  }
  const error = { kind: "msp", message: "oh", data_kind: "network", code: -1, data: { code: 2 } };
  compare(
    "acpState",
    { id: 3, error: { ...error, dataKind: "other" } },
    { id: 3, error: { ...error, dataKind: "network" } },
  );
  compare("codex", { event: "request", params: { method: "x", id: false } }, undefined);
  compare(
    "codex",
    { event: "turnContext", params: { threadId: "t", change: "failed", extra: 1 } },
    { event: "turnContext", params: { threadId: "t", change: "failed" } },
  );
  compare(
    "codex",
    { id: 4, error: { kind: "appServer", message: "no", code: -32600, data: null, errno: null } },
    { id: 4, error: { kind: "appServer", message: "no", code: -32600, data: null, detail: null } },
  );
  compare("codex", { id: 5, error: { message: "no kind" } }, { id: 5, failure: "Codex daemon request failed." });
  compare("instructions", { id: 1 }, { id: 1, result: null });
  return count;
}

function checkMessages() {
  const action = {
    type: "approval",
    decision: "accept",
    token: "sample",
    actorId: "user",
    target: { platformChannelId: "room", replyThreadId: null },
    platformMessageId: "5",
  };
  const reply = { route: "answerCallback", callbackQueryId: "123", action };
  const raw = JSON.stringify({ result: { ...reply, action: { ...action, extra: "drop" } } });
  const project = nativeStringFilter("openbot_native_process_reply_v1");
  assert.deepEqual(document(project(`messagingTelegramRoute\n${raw}`)), reply);
  assert.deepEqual(decodeProcessReply("messagingTelegramRoute", raw), reply);
  const invalid = { ...reply, action: { ...action, decision: "other" } };
  assert.equal(decodeProcessReply("messagingTelegramRoute", JSON.stringify({ result: invalid })), undefined);
  assert.equal(projectReply("messagingTelegramRoute", invalid), undefined);
  assert.deepEqual(decodeProcessReply("messagingDiscordHistory", JSON.stringify({ result: { messages: [] } })), {
    messages: [],
  });
  assert.deepEqual(decodeProcessReply("messagingSlackInbound", JSON.stringify({ result: { message: null } })), {
    message: null,
  });
  const request = nativeStringFilter("openbot_native_messaging_catalog_v1");
  const layout = request(JSON.stringify([digest(messages), "requestLayout", { method: "telegram.contentPlan" }]));
  assert.ok(layout);
  const plan: { fields: Record<string, string[]> } = JSON.parse(layout);
  assert.deepEqual(plan.fields.names, ["0", "1"]);
  assert.deepEqual(plan.fields.buttons, ["label", "action", "token"]);
  const button = { label: "Done", action: "stop", token: "sample" };
  const expected = { rendered: "reply", names: [["id", "name"]], buttons: [button], prefixes: { stop: "s:" } };
  const translate = messagingTranslationsNative((method, params, decode) => {
    assert.equal(method, "contentPlan");
    assert.deepEqual(params, expected);
    const value = decode(null);
    if (value === undefined) return Effect.die(new Error("missing decode"));
    return Effect.succeed(value);
  })("telegram.contentPlan", () => true);
  const run = () =>
    Effect.runSync(translate("reply", expected.names, [{ ...button, extra: "drop" }], expected.prefixes));
  assert.equal(run(), true);
}

function checkCrm() {
  const page = { data: [{ id: "c1", name: "Ada", extra: true }], has_more: false };
  assert.deepEqual(decodeProcessReply("crmStripeCustomers", JSON.stringify(page)), {
    data: [{ id: "c1", name: "Ada" }],
    has_more: false,
  });
  assert.equal(decodeProcessReply("crmStripeCustomers", JSON.stringify({ ...page, data: [{ id: 1 }] })), undefined);
  const activity: CrmActivity = {
    id: "a",
    customerId: "c",
    actor: { kind: "person", id: null, name: null },
    kind: "payment-created",
    details: { amountMinor: 512, currency: "USD", label: "Plan" },
    proposedBy: null,
    createdAt: "2026-01-01",
  };
  assert.deepEqual(crmActivityProjectionNative("payment-created", null, new Set(["amounts"])), {
    skip: false,
    hideFromTo: false,
    drop: ["amountMinor", "amount"],
    amountKeys: [],
  });
  const view = () => crmActivityView(activity, new Set(["amounts"]));
  const hidden = { at: activity.createdAt, kind: activity.kind, by: "owner", label: "Plan" };
  assert.deepEqual(view(), hidden);
  assert.deepEqual(crmActivityView(activity, new Set()), { ...hidden, amount: "5.12 USD" });
}

function checkWorkflows() {
  const chat = {
    connection: "trigger",
    useOrigin: "trigger",
    origin: "a",
    placePresent: false,
    action: "post",
    emojiValues: ["ok"],
    hasInput: true,
    hasBody: false,
  };
  assert.deepEqual(workflowProjection("slackOutput", chat), { error: "placeMissing" });
  assert.deepEqual(workflowProjection("telegramOutput", chat), { error: "eventText" });
  assert.deepEqual(
    workflowProjection("editFields", { beforeNames: ["title", "event"], patchKeys: ["event", "media"] }),
    { names: ["title", "event", "media"], checkEvent: true, checkMedia: true },
  );
  assert.deepEqual(
    workflowProjection("higgsfieldChoices", {
      kind: "image",
      specs: { aspect: "1:1", options: [{ name: "tone", value: "warm" }], resolution: "2K", transparent: true },
      plan: {
        options: { tone: { warm: "vivid" }, fast: { off: false } },
        defaults: { fast: "off" },
        background: { param: "remove_bg" },
      },
    }),
    { tone: "vivid", fast: false, aspect_ratio: "1:1", resolution: "2k", remove_bg: true },
  );
}

function checkAgents() {
  const project = nativeStringFilter("openbot_native_agent_catalog_v1");
  for (const mode of ["media", "text", "webSearch"] as const) {
    const settings = () => generationSettings(mode);
    assert.ok(project(JSON.stringify([digest(agent), "generation", mode, {}])));
    assert.equal(settings().features.image_generation, mode === "media");
    assert.equal(settings().web_search, mode === "webSearch" ? "live" : "disabled");
    assert.deepEqual(generationInstructions(mode), agent.generation.instructions[mode]);
  }
  for (const [tool, expected] of Object.entries(TOOL_HANDLING)) assert.deepEqual(toolHandling(tool), expected, tool);
}

const database = checkDatabase();
const frames = checkFrames();
checkMessages();
checkCrm();
checkWorkflows();
checkAgents();
const interrupts = await checkImageInterrupt();
const report = { database, frames, interrupts, messaging: true, crm: true, workflows: true, agents: true };
const folder = resolve(import.meta.dirname, "../.openbot-build/backend-rust-routing-parity");
mkdirSync(folder, { recursive: true });
const text = `${JSON.stringify(report, null, 2)}\n`;
writeFileSync(resolve(folder, "report.json"), text);
process.stdout.write(text);
