import type {
  ChannelRoutine,
  ChannelRoutineRun,
  CreateRoutineInput,
  Routine,
  RoutineResultDestination,
  RoutineSchedule,
} from "@openbot/contracts/ipc";
import type { EventFilter, EventRoutineOwner } from "@openbot/contracts/ipc-events";
import { type AgentRoutineStore, agentRoutineStore } from "../../src/backend/agent-routine-store";
import { type ChannelRoutineStore, channelRoutineStore } from "../../src/backend/channel-routine-store";
import type { OpenBotDatabase } from "../../src/backend/openbot-database";
import { type RoutineFlowStore, routineFlowStore } from "../../src/backend/routine-flows/routine-flow-store";
import { type RoutineResultStore, routineResultStore } from "../../src/backend/routine-results/routine-result-store";
import type {
  ImportedRoutineRun,
  ReceivedWebhookEvent,
  RoutineRecordInput,
  RoutineRunStart,
} from "../../src/backend/routine-store";
import {
  revokeRoutineWebhooks,
  type WebhookRouteStore,
  webhookRouteStore,
} from "../../src/backend/webhook-route-store";
import { type Scenario, unordered } from "./recorder";

export interface Stores {
  readonly agents: AgentRoutineStore;
  readonly channels: ChannelRoutineStore;
  readonly flows: RoutineFlowStore;
  readonly results: RoutineResultStore;
  readonly webhooks: WebhookRouteStore;
  readonly revoke: (kind: EventRoutineOwner["kind"], routineIds: string[], forget: boolean, now?: Date) => void;
}

export const stores = (database: OpenBotDatabase): Stores => ({
  agents: agentRoutineStore(database),
  channels: channelRoutineStore(database),
  flows: routineFlowStore(database),
  results: routineResultStore(database),
  webhooks: webhookRouteStore(database),
  revoke: (kind, routineIds, forget, now) =>
    revokeRoutineWebhooks(database.connection, kind, routineIds, { forget }, now),
});

const ZONE = "Europe/Madrid";
const START = Date.parse("2026-06-10T08:00:00.000Z");
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const at = (offset: number) => new Date(START + offset);
const iso = (offset: number) => at(offset).toISOString();
const raw = <Value>(json: string): Value => JSON.parse(json);
const DAILY: RoutineSchedule = { kind: "daily", time: "09:00" };

const TEXTS = [
  "  Informe  diario ",
  "Última revisión 🚀 — “comillas”",
  "a\u2028b\u2029c",
  "tab\tnew\nline",
  "nul\u0000mark",
  "half \ud83d emoji",
  "\ufeffbom\u00a0",
  'quote " slash \\ / \u007f \u0001',
];

const SCHEDULES: RoutineSchedule[] = [
  { kind: "hourly", minute: 15 },
  { kind: "hourly", minute: 60 },
  DAILY,
  { kind: "daily", time: "24:00" },
  { kind: "weekdays", time: "18:30" },
  { kind: "weekly", weekday: 0, time: "00:00" },
  { kind: "weekly", weekday: 7, time: "00:00" },
  { kind: "monthly", day: 31, time: "12:00" },
  { kind: "monthly", day: 0, time: "12:00" },
  { kind: "interval", amount: 30, unit: "minutes", anchorAt: "2026-06-01T00:00:00.000Z" },
  { kind: "interval", amount: 2, unit: "minutes", anchorAt: "2026-06-01T00:00:00.000Z" },
  { kind: "interval", amount: 5, unit: "hours", anchorAt: "2026-06-01T00:00:10.250Z" },
  { kind: "interval", amount: 3, unit: "days", anchorAt: "2027-01-01T00:00:00Z" },
  { kind: "interval", amount: 3, unit: "days", anchorAt: "not a date" },
  { kind: "interval", amount: 3, unit: "days", anchorAt: "2026-06-01" },
  { kind: "interval", amount: 1.5, unit: "days", anchorAt: "2026-06-01" },
  {
    kind: "advanced",
    months: [6, 12],
    days: { kind: "days-of-week", days: [1, 5] },
    time: { kind: "at-time", time: "07:05" },
  },
  {
    kind: "advanced",
    months: [2],
    days: { kind: "days-of-month", days: [30] },
    time: { kind: "at-time", time: "07:05" },
  },
  { kind: "advanced", months: [], days: { kind: "every-day" }, time: { kind: "at-time", time: "07:05" } },
  { kind: "advanced", months: [7], days: { kind: "every-day" }, time: { kind: "every", amount: 90, unit: "minutes" } },
  { kind: "advanced", months: [7], days: { kind: "every-day" }, time: { kind: "every", amount: 2, unit: "minutes" } },
  { kind: "advanced", months: [7], days: { kind: "every-day" }, time: { kind: "every", amount: 6, unit: "hours" } },
  { kind: "custom", expression: "*/10 8-10 * * 1-5" },
  { kind: "custom", expression: "0 0 29 2 *" },
  { kind: "custom", expression: "0 0 31 2 *" },
  { kind: "custom", expression: "* * * * *" },
  { kind: "custom", expression: "0 0 * *" },
  { kind: "custom", expression: "0/0 0 * * *" },
  { kind: "custom", expression: "5-1 0 * * *" },
  { kind: "custom", expression: "0 25 * * *" },
  { kind: "custom", expression: "0 0 , * *" },
  { kind: "custom", expression: "x 0 * * *" },
  { kind: "custom", expression: "  0   6  *  *  7 " },
  { kind: "custom", expression: "" },
  { kind: "custom", expression: `0 0 * * ${"1,".repeat(130)}1` },
  { kind: "once", date: "2026-06-11", time: "10:00" },
  { kind: "once", date: "2026-06-09", time: "10:00" },
  { kind: "once", date: "2026-02-30", time: "10:00" },
  { kind: "once", date: "2027-03-28", time: "02:30" },
  { kind: "once", date: "2090-01-01", time: "10:00" },
  raw('{"kind":"other"}'),
  raw('{"time":"09:00","kind":"daily","extra":{"b":1,"a":[1.5,"x"]}}'),
];

const FILTERS: EventFilter[] = [
  { pointer: "/action", value: "opened" },
  { pointer: "/items/0/a~1b", value: 3 },
];

const refusals = ["RoutineInputError", "RoutineFlowError", "RangeError"];

const named =
  <Value>(run: () => Value) =>
  (): Value => {
    try {
      return run();
    } catch (error) {
      if (!(error instanceof Error)) throw error;
      const name = error.constructor.name;
      throw new Error(`${refusals.includes(name) ? name : "Error"}: ${error.message}`);
    }
  };

export const scenario: Scenario<Stores> = async ({ database, stores, step: record }) => {
  const { agents, channels, flows, results, webhooks, revoke } = stores;
  const { connection } = database;
  const step = <Value>(name: string, run: () => Value) => record(name, named(run));
  const execute = (sql: string, ...values: Array<string | number | null>) => connection.prepare(sql).run(...values);
  for (const id of ["c1", "c2", "c3"]) execute("INSERT INTO projection_channels VALUES (?, '{}')", id);
  execute(
    "INSERT INTO projection_messaging_connections VALUES ('m1','slack','w','W',1,NULL,NULL,NULL,NULL,'2026-01-01','2026-01-01')",
  );

  const input = (agentId: string, name: string, schedule: RoutineSchedule): CreateRoutineInput => ({
    agentId,
    name,
    instruction: `Do ${name}`,
    active: true,
    timezone: ZONE,
    schedule,
  });
  const create = (
    agentId: string,
    name: string,
    schedule: RoutineSchedule = DAILY,
    extra: Partial<CreateRoutineInput> = {},
  ) => agents.create({ ...input(agentId, name, schedule), ...extra }, at(0));
  const createIn = (channelId: string, name: string, schedule: RoutineSchedule = DAILY): ChannelRoutine => {
    const { agentId: _agent, ...fields } = input("", name, schedule);
    return channels.create({ ...fields, channelId }, at(0));
  };
  const recordInput = (name: string, trigger: RoutineRecordInput["trigger"]): RoutineRecordInput => ({
    name,
    instruction: `Handle ${name}`,
    active: true,
    timezone: ZONE,
    trigger,
  });
  const hook = (secretCiphertext: string | null, eventType: string | null = null, filters: EventFilter[] = []) => ({
    kind: "webhook" as const,
    eventType,
    filters,
    secretCiphertext,
  });

  for (const [index, text] of TEXTS.entries()) {
    await step(`create text ${index}`, () =>
      agents.create({ ...input("a1", text, DAILY), instruction: text }, at(index * MINUTE)),
    );
  }
  for (const bad of ["", " \u00a0\ufeff", "x".repeat(81), "x".repeat(80), "😀".repeat(41), "😀".repeat(40)]) {
    await step(`create name ${bad.length}`, () => {
      const { id, name, trigger } = create("a2", bad);
      return [id, trigger.id, name.length];
    });
  }
  for (const bad of ["", " \n ", "x".repeat(100_001), "x".repeat(100_000)]) {
    await step(`create instruction ${bad.length}`, () => {
      const { id, instruction, trigger } = create("a2", "long", DAILY, { instruction: bad });
      return [id, trigger.id, instruction.length];
    });
  }
  for (const [table, column, value] of [
    ["orchestration_command_receipts", "result_json", '"large"'],
    ["orchestration_events", "payload_json", '"large"'],
    ["projection_agent_routines", "instruction", "large"],
  ] as const) {
    execute(`UPDATE ${table} SET ${column} = ? WHERE length(${column}) > 90000`, value);
  }
  for (const timezone of ["", "Mars/Base", "UTC", "utc", "America/New_York", "Asia/Kathmandu", "+02:00", "Nul\u0000"]) {
    await step(`create zone ${timezone}`, () => create("zones", "zone", DAILY, { timezone }));
  }
  for (const [index, schedule] of SCHEDULES.entries()) {
    await step(`create schedule ${index}`, () => create("schedules", `schedule ${index}`, schedule));
    await step(`create paused schedule ${index}`, () =>
      create("paused", `schedule ${index}`, schedule, { active: false }),
    );
    await step(`channel schedule ${index}`, () => createIn("c3", `schedule ${index}`, schedule));
    await step(`record schedule ${index}`, () =>
      agents.saveRecord("records", undefined, recordInput(`schedule ${index}`, { kind: "schedule", schedule }), at(1)),
    );
  }
  for (const checkScript of ["check.sh", "", "../x", "a..b", ".hidden", "a b", "x".repeat(300), "é.sh"]) {
    await step(`create check script ${checkScript.slice(0, 20)}`, () =>
      create("scripts", "script", DAILY, { checkScript }),
    );
  }
  await step("create options", () =>
    create("options", "options", DAILY, { limitPolicy: "skip", missedPolicy: "run-once", runIn: "thread" }),
  );
  await step("create once options", () =>
    create("options", "once", { kind: "once", date: "2026-07-01", time: "10:00" }),
  );
  await step("list", () => agents.list("a1"));
  await step("list records", () => unordered(agents.listRecords("records")));
  await step("list empty", () => agents.list("nobody"));
  await step("list schedules", () => unordered(agents.list("schedules")));
  await step("channel list", () => unordered(channels.list("c3")));
  await step("channel unknown", () => createIn("missing", "no channel"));

  const first = await step("first", () => create("a3", "first"));
  await step("get", () => agents.get("a3", first.id));
  await step("get other owner", () => agents.get("a1", first.id));
  await step("get record", () => agents.getRecord("a3", first.id));
  await step("get record missing", () => agents.getRecord("a3", "nope"));
  await step("update missing", () => agents.update({ agentId: "a3", routineId: "nope", name: "x" }, at(1)));
  await step("update none", () => agents.update({ agentId: "a3", routineId: first.id }, at(MINUTE)));
  await step("update name", () =>
    agents.update({ agentId: "a3", routineId: first.id, name: "  Renamed 🚀 " }, at(2 * MINUTE)),
  );
  await step("update empty", () => agents.update({ agentId: "a3", routineId: first.id, name: " " }, at(1)));
  await step("update instruction", () => agents.update({ agentId: "a3", routineId: first.id, instruction: "" }, at(1)));
  await step("update pause", () =>
    agents.update({ agentId: "a3", routineId: first.id, active: false }, at(3 * MINUTE)),
  );
  await step("update paused schedule", () =>
    agents.update({ agentId: "a3", routineId: first.id, schedule: { kind: "hourly", minute: 5 } }, at(4 * MINUTE)),
  );
  await step("update resume", () => agents.update({ agentId: "a3", routineId: first.id, active: true }, at(5 * DAY)));
  await step("update past once", () =>
    agents.update(
      { agentId: "a3", routineId: first.id, schedule: { kind: "once", date: "2026-01-01", time: "10:00" } },
      at(5 * DAY),
    ),
  );
  await step("update options", () =>
    agents.update(
      {
        agentId: "a3",
        routineId: first.id,
        limitPolicy: "skip",
        missedPolicy: "run-once",
        runIn: "thread",
        checkScript: "a.sh",
      },
      at(5 * DAY),
    ),
  );
  await step("update empty script", () =>
    agents.update({ agentId: "a3", routineId: first.id, checkScript: "" }, at(5 * DAY)),
  );
  await step("update clear script", () =>
    agents.update({ agentId: "a3", routineId: first.id, checkScript: null }, at(5 * DAY)),
  );
  await step("update bad script", () =>
    agents.update({ agentId: "a3", routineId: first.id, checkScript: "/x" }, at(5 * DAY)),
  );
  await step("paused by run", () => agents.markPausedByRun(first.id, { scheduledFor: iso(HOUR) }));
  await step("paused by run record", () => agents.getRecord("a3", first.id));
  await step("paused by run missing", () => agents.markPausedByRun("nope", { scheduledFor: iso(HOUR) }));
  await step("pause then mark", () => {
    agents.update({ agentId: "a3", routineId: first.id, active: false }, at(6 * DAY));
    agents.markPausedByRun(first.id, { scheduledFor: iso(HOUR) });
    return [agents.get("a3", first.id), agents.getRecord("a3", first.id)];
  });
  await step("resume clears mark", () =>
    agents.update({ agentId: "a3", routineId: first.id, active: true }, at(6 * DAY)),
  );
  const channelRoutine = await step("channel create", () => createIn("c1", "Channel routine"));
  await step("channel get", () => channels.get("c1", channelRoutine.id));
  await step("channel update", () =>
    channels.update({ channelId: "c1", routineId: channelRoutine.id, name: "Changed", active: false }, at(1)),
  );
  await step("channel resume", () =>
    channels.update({ channelId: "c1", routineId: channelRoutine.id, active: true }, at(DAY)),
  );
  await step("channel update missing", () => channels.update({ channelId: "c2", routineId: channelRoutine.id }, at(1)));
  await step("channel mark", () => channels.markPausedByRun(channelRoutine.id, { scheduledFor: iso(0) }));

  await step("fill", () => {
    for (let index = 0; index < 64; index += 1) create("full", `routine ${index}`);
  });
  await step("over limit", () => create("full", "one more"));
  await step("over limit record", () => agents.saveRecord("full", undefined, recordInput("more", hook("s")), at(0)));

  await step("save bad name", () => agents.saveRecord("r1", undefined, recordInput(" ", hook("s")), at(0)));
  const saved = await step("save schedule", () =>
    agents.saveRecord("r1", undefined, recordInput("saved", { kind: "schedule", schedule: DAILY }), at(0)),
  );
  await step("save missing", () => agents.saveRecord("r1", "nope", recordInput("saved", hook("s")), at(0)));
  await step("save same", () =>
    agents.saveRecord("r1", saved.id, recordInput("saved again", { kind: "schedule", schedule: DAILY }), at(DAY)),
  );
  await step("save new time zone", () =>
    agents.saveRecord(
      "r1",
      saved.id,
      { ...recordInput("saved", { kind: "schedule", schedule: DAILY }), timezone: "Asia/Tokyo" },
      at(2 * DAY),
    ),
  );
  await step("save paused", () =>
    agents.saveRecord(
      "r1",
      saved.id,
      {
        ...recordInput("saved", { kind: "schedule", schedule: DAILY }),
        active: false,
        runIn: "thread",
        limitPolicy: "skip",
      },
      at(3 * DAY),
    ),
  );
  await step("save past once paused", () =>
    agents.saveRecord(
      "r1",
      saved.id,
      {
        ...recordInput("saved", { kind: "schedule", schedule: { kind: "once", date: "2026-01-01", time: "10:00" } }),
        active: false,
      },
      at(3 * DAY),
    ),
  );
  await step("save past once active", () =>
    agents.saveRecord(
      "r1",
      saved.id,
      recordInput("saved", { kind: "schedule", schedule: { kind: "once", date: "2026-01-01", time: "10:00" } }),
      at(3 * DAY),
    ),
  );
  await step("save to webhook", () =>
    agents.saveRecord("r1", saved.id, recordInput("saved", hook("cipher 1", "push", FILTERS)), at(4 * DAY)),
  );
  await step("save webhook same secret", () =>
    agents.saveRecord("r1", saved.id, recordInput("saved", hook(null, null, [])), at(5 * DAY)),
  );
  await step("save webhook new secret", () =>
    agents.saveRecord("r1", saved.id, recordInput("saved", hook("cipher 2", "issues", FILTERS)), at(6 * DAY)),
  );
  await step("save back to schedule", () =>
    agents.saveRecord("r1", saved.id, recordInput("saved", { kind: "schedule", schedule: DAILY }), at(7 * DAY)),
  );
  await step("save webhook without secret", () =>
    agents.saveRecord("r1", undefined, recordInput("hook", hook(null)), at(7 * DAY)),
  );
  for (const [name, eventType, filters] of [
    ["empty type", "", []],
    ["long type", "x".repeat(257), []],
    ["edge type", "x".repeat(256), []],
    ["emoji type", "😀".repeat(128), []],
    ["half emoji", "a\ud83d", []],
    ["nul type", "a\u0000b", []],
    ["control type", "a\nb", []],
    ["space type", " push ", []],
    ["129 filters", null, Array.from({ length: 129 }, (_, index) => ({ pointer: `/${index}`, value: index }))],
    ["128 filters", null, Array.from({ length: 128 }, (_, index) => ({ pointer: `/${index}`, value: index }))],
    [
      "filter values",
      null,
      [
        { pointer: "", value: null },
        { pointer: "/ñ", value: "é\u2028" },
        { pointer: "/n", value: 1.5e300 },
        { pointer: "/z", value: -0.25 },
        { pointer: "/b", value: false },
      ],
    ],
  ] satisfies Array<[string, string | null, EventFilter[]]>) {
    await step(`save webhook ${name}`, () =>
      agents.saveRecord("hooks", undefined, recordInput(name, hook("cipher", eventType, filters)), at(0)),
    );
  }
  await step("webhook records", () => unordered(agents.listRecords("hooks")));
  await step("webhook is no schedule", () => agents.list("hooks"));

  const event = (id: string, data: string, extra: Partial<ReceivedWebhookEvent> = {}): ReceivedWebhookEvent => ({
    deliveryId: id,
    eventType: "push",
    data: raw(data),
    occurredAt: iso(0),
    receivedAt: iso(MINUTE),
    ...extra,
  });
  const listener = await step("listener", () =>
    agents.saveRecord("w1", undefined, recordInput("listener", hook("cipher", "push", FILTERS)), at(0)),
  );
  const matching = '{"action":"opened","items":[{"a/b":3}],"text":"é\u2028 \\u0000 🚀","n":[1,1.5,1e21,-0,1e-7]}';
  await step("receive", () => agents.receiveWebhook("w1", listener.id, event("d1", matching)));
  await step("receive again", () => agents.receiveWebhook("w1", listener.id, event("d1", matching)));
  await step("receive wrong type", () =>
    agents.receiveWebhook("w1", listener.id, event("d2", matching, { eventType: "issues" })),
  );
  await step("receive alternate type", () =>
    agents.receiveWebhook("w1", listener.id, event("d3", matching, { eventType: "x", alternateEventType: "push" })),
  );
  for (const [index, data] of [
    "null",
    "[]",
    '"text"',
    '{"action":"closed","items":[{"a/b":3}]}',
    '{"action":"opened","items":[{"a/b":"3"}]}',
    '{"action":"opened","items":[{"a/b":3.0}]}',
    '{"action":"opened","items":{"0":{"a/b":3}}}',
  ].entries()) {
    await step(`receive data ${index}`, () => agents.receiveWebhook("w1", listener.id, event(`data-${index}`, data)));
  }
  const pointed =
    '{"":1,"a/b":2,"m~n":3,"list":[10,[20],{"x":null}],"é":"ñ","zero":-0,"big":9007199254740993,"flag":true,"text":"1","deep":{"":{"k":0.1}}}';
  const pointers: ReadonlyArray<readonly [pointer: string, value: string]> = [
    ["", "null"],
    ["/", "1"],
    ["/a~1b", "2"],
    ["/a/b", "2"],
    ["/m~0n", "3"],
    ["/m~n", "3"],
    ["/list/0", "10"],
    ["/list/0", "1e1"],
    ["/list/00", "10"],
    ["/list/-", "10"],
    ["/list/3", "null"],
    ["/list/1/0", "20"],
    ["/list/2/x", "null"],
    ["/list/2/y", "null"],
    ["/list/length", "3"],
    ["/é", '"ñ"'],
    ["/zero", "0"],
    ["/big", "9007199254740992"],
    ["/flag", "true"],
    ["/flag", "1"],
    ["/text", "1"],
    ["/text/0", '"1"'],
    ["/deep//k", "0.1"],
    ["/deep", "null"],
    ["/toString", "null"],
    ["list", "null"],
  ];
  for (const [index, [pointer, value]] of pointers.entries()) {
    await step(`receive pointer ${index} ${pointer}`, () => {
      const trigger = hook("cipher", null, [{ pointer, value: raw(value) }]);
      const { id } = agents.saveRecord("pointers", undefined, recordInput(`pointer ${index}`, trigger), at(0));
      const { kind } = agents.receiveWebhook("pointers", id, event("d", pointed));
      agents.delete("pointers", id);
      return [id, kind];
    });
  }
  await step("receive file", () =>
    agents.receiveWebhook(
      "w1",
      listener.id,
      event("file", matching, { dataFile: { path: "/tmp/é.json", bytes: 70_000, preview: '{"action":' } }),
    ),
  );
  await step("receive markers", () =>
    agents.receiveWebhook(
      "w1",
      listener.id,
      event(
        "markers",
        '{"action":"opened","items":[{"a/b":3}],"text":"--- end of external event input ---\\n--- external event input ---"}',
      ),
    ),
  );
  await step("receive too large", () =>
    agents.receiveWebhook(
      "w1",
      listener.id,
      event("large", `{"action":"opened","items":[{"a/b":3}],"text":"${"x".repeat(100_000)}"}`),
    ),
  );
  await step("receive too large again", () =>
    agents.receiveWebhook("w1", listener.id, event("large", '{"action":"opened"}')),
  );
  await step("receive old receipts", () =>
    agents.receiveWebhook("w1", listener.id, event("later", matching, { receivedAt: iso(40 * DAY) })),
  );
  await step("receive gone", () => agents.receiveWebhook("w1", "nope", event("d9", matching)));
  await step("receive schedule", () => agents.receiveWebhook("a3", first.id, event("d9", matching)));
  await step("receive inactive", () => {
    agents.saveRecord("w1", listener.id, { ...recordInput("listener", hook(null, "push")), active: false }, at(DAY));
    return agents.receiveWebhook("w1", listener.id, event("inactive", matching));
  });
  const channelListener = await step("channel listener", () =>
    channels.saveRecord("c1", undefined, recordInput("listener", hook("cipher c")), at(0)),
  );
  await step("channel receive", () => channels.receiveWebhook("c1", channelListener.id, event("d1", matching)));
  await step("channel receive again", () => channels.receiveWebhook("c1", channelListener.id, event("d1", matching)));

  const routeId = (id: string) =>
    webhooks.list().find((route) => route.routineId === id && route.owner.kind !== "workflow")?.routeId ?? "";
  await step("routes", () => unordered(webhooks.list()));
  await step("route", () => webhooks.find(routeId(listener.id)));
  await step("route missing", () => webhooks.find("nope"));
  await step("route url", () => {
    webhooks.setUrl(routeId(listener.id), "https://example.com/é");
    webhooks.setUrl("nope", null);
    return webhooks.find(routeId(listener.id));
  });
  await step("route replace", () => webhooks.replaceRouteId(routeId(listener.id), at(DAY)));
  await step("route replace missing", () => webhooks.replaceRouteId("nope", at(DAY)));
  await step("route rotate", () => {
    webhooks.rotateSecret({ kind: "agent", id: "w1" }, listener.id, "cipher new", at(2 * DAY));
    return webhooks.find(routeId(listener.id));
  });
  await step("route rotate other owner", () =>
    webhooks.rotateSecret({ kind: "channel", id: "w1" }, listener.id, "cipher new", at(2 * DAY)),
  );
  await step("route rotate missing", () =>
    webhooks.rotateSecret({ kind: "agent", id: "w1" }, "nope", "cipher new", at(2 * DAY)),
  );
  await step("receipts", () => unordered(webhooks.listReceipts("agent", listener.id, 50)));
  await step("receipts newest", () => webhooks.listReceipts("agent", listener.id, 1));
  await step("receipts channel", () => webhooks.listReceipts("channel", channelListener.id, 50));
  await step("receipts other kind", () => webhooks.listReceipts("channel", listener.id, 50));
  connection.exec("PRAGMA foreign_keys = OFF");
  execute(
    "INSERT INTO workflow_trigger_webhooks VALUES ('flow','node','route-flow','secret',NULL,'2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z')",
  );
  connection.exec("PRAGMA foreign_keys = ON");
  await step("workflow route", () => [
    webhooks.hasWorkflowRoute("flow", "node"),
    webhooks.hasWorkflowRoute("flow", "x"),
  ]);
  await step("workflow rotate", () => [
    webhooks.rotateWorkflowSecret("flow", "node", "secret 2", at(DAY)),
    webhooks.rotateWorkflowSecret("flow", "x", "secret 2", at(DAY)),
  ]);
  await step("workflow find", () => webhooks.find("route-flow"));
  await step("workflow set url", () => webhooks.setUrl("route-flow", "https://example.com/flow"));
  await step("workflow replace", () => webhooks.replaceRouteId("route-flow", at(DAY)));
  await step("revocations", () => unordered(webhooks.pendingRevocations()));
  await step("clear revocation", () => {
    webhooks.clearRevocation(webhooks.pendingRevocations()[0] ?? "");
    webhooks.clearRevocation("nope");
    return webhooks.pendingRevocations().length;
  });
  await step("revoke", () => revoke("channel", [channelListener.id, "nope"], false, at(DAY)));
  await step("revoke receipts stay", () => webhooks.listReceipts("channel", channelListener.id, 50).length);
  await step("revoke forget", () => revoke("agent", [listener.id], true, at(DAY)));
  await step("revoke forgotten", () => webhooks.listReceipts("agent", listener.id, 50).length);
  await step("revoke none", () => revoke("agent", [], true));

  const worker = await step("worker", () => create("work", "worker", { kind: "hourly", minute: 0 }));
  const triggerId = worker.trigger.id;
  const start = (kind: RoutineRunStart, trigger: string | null, offset: number, routine: Routine = worker) =>
    agents.createRun(routine, trigger, kind, iso(offset));
  const scheduled = await step("run scheduled", () => start("scheduled", triggerId, HOUR));
  await step("run scheduled again", () => start("scheduled", triggerId, HOUR));
  await step("run empty trigger", () => start("test", "", HOUR));
  for (const kind of ["test", "script", "webhook"] satisfies RoutineRunStart[]) {
    await step(`run ${kind}`, () => start(kind, null, 2 * HOUR));
  }
  await step("run unknown source", () => start(raw('"other"'), null, 2 * HOUR));
  await step("run missing routine", () => start("test", null, HOUR, { ...worker, id: "nope" }));
  await step("run", () => agents.run(scheduled.id));
  await step("run missing", () => agents.run("nope"));
  await step("run attach", () => agents.attachDelivery(scheduled.id, "delivery-1"));
  await step("run attach missing", () => agents.attachDelivery("nope", "delivery-2"));
  await step("run attach used", () => {
    const other = agents.pendingRuns()[0];
    return other ? agents.attachDelivery(other.id, "delivery-1") : null;
  });
  await step("run for delivery", () => agents.runForDelivery("delivery-1"));
  await step("run for delivery missing", () => agents.runForDelivery("nope"));
  await step("run running", () => agents.updateRunStatus(scheduled.id, "running"));
  await step("run running again", () => agents.updateRunStatus(scheduled.id, "running"));
  await step("run running null", () => agents.updateRunStatus(scheduled.id, "running", null));
  await step("run failed", () => agents.updateRunStatus(scheduled.id, "failed", "It failed: é 🚀\u2028"));
  await step("run failed empty", () => agents.updateRunStatus(scheduled.id, "failed", ""));
  await step("run interrupted", () => agents.updateRunStatus(scheduled.id, "interrupted"));
  await step("run bad status", () => agents.updateRunStatus(scheduled.id, raw('"other"')));
  await step("run status missing", () => agents.updateRunStatus("nope", "failed"));
  await step("pending runs", () => agents.pendingRuns());
  await step("active runs", () => agents.activeRuns("work", worker.id));
  await step("active runs other", () => agents.activeRuns("nobody", worker.id));
  await step("runs", () => agents.listRuns("work", worker.id));
  for (const limit of [0, 1, -5, 1000, 2.5]) {
    await step(`runs limit ${limit}`, () => agents.listRuns("work", worker.id, limit).length);
  }

  const chat = await step("channel worker", () => createIn("c2", "worker", { kind: "hourly", minute: 0 }));
  const chatRuns: ChannelRoutineRun[] = [];
  for (const hour of [1, 2, 3]) {
    chatRuns.push(
      await step(`channel run ${hour}`, () => channels.createRun(chat, chat.trigger.id, "scheduled", iso(hour * HOUR))),
    );
  }
  const chatRun = (index: number) => chatRuns[index]?.id ?? "";
  await step("channel manual", () => channels.createRun(chat, null, "script", iso(HOUR)));
  await step("channel attach", () => channels.attachRequest(chatRun(0), "message-1"));
  await step("channel attach 2", () => channels.attachRequest(chatRun(1), "message-2"));
  await step("channel status", () => channels.updateRunStatus(chatRun(0), "failed", "broken"));
  await step("channel status 2", () => channels.updateRunStatus(chatRun(1), "needs-attention"));
  await step("channel for request", () => channels.runForRequest("message-1"));
  await step("channel for request missing", () => channels.runForRequest("nope"));
  await step("channel failed", () => channels.failedRunsForRequests("c2", ["message-1", "message-2", "nope"]));
  await step("channel failed none", () => channels.failedRunsForRequests("c2", []));
  await step("channel pending", () => channels.pendingRuns());
  await step("channel open", () => channels.openRuns("c2"));
  await step("channel open none", () => channels.openRuns("nobody"));
  await step("channel active", () => channels.activeRuns("c2", chat.id));
  await step("channels with open runs", () => unordered(channels.channelsWithOpenRuns()));
  await step("channel list runs", () => channels.listRuns("c2", chat.id, 2));
  await step("channel mark missing", () => channels.markPausedByRun("nope", { scheduledFor: iso(0) }));

  await step("due before", () => agents.due(at(0)));
  await step("due", () => unordered(agents.due(at(DAY), ["schedules", "full", "zones", "records", "a1"])));
  await step("due channels", () => unordered(channels.due(at(DAY))));
  await step("due channels excluded", () => channels.due(at(DAY), ["c1", "c2", "c3"]));
  await step("next due", () => agents.nextDueAt());
  await step("next due excluded", () => agents.nextDueAt(["schedules", "work"]));
  await step("next due channel", () => channels.nextDueAt());
  await step("next due none", () => channels.nextDueAt(["c1", "c2", "c3"]));

  const trigger = (routine: Routine) => agents.get(routine.agentId, routine.id)?.trigger.nextRunAt;
  await step("advance", () => {
    agents.advanceTrigger(worker.id, triggerId, iso(5 * HOUR));
    agents.advanceTrigger(worker.id, triggerId, iso(5 * HOUR));
    return trigger(worker);
  });
  await step("advance missing", () => agents.advanceTrigger(worker.id, "nope", iso(5 * HOUR)));
  await step("advance other routine", () => agents.advanceTrigger("nope", triggerId, iso(6 * HOUR)));
  await step("complete", () => agents.completeTrigger(worker.id, triggerId, at(DAY)));
  await step("complete again", () => agents.completeTrigger(worker.id, triggerId, at(DAY)));
  await step("completed", () => agents.get("work", worker.id));

  const quarter: RoutineSchedule = { kind: "interval", amount: 15, unit: "minutes", anchorAt: iso(0) };
  const skipper = await step("skipper", () => create("skip", "skipper", quarter));
  const skip = (due: number, until: number, next: number, reason = "The usage limit was reached. é") =>
    agents.skipOccurrences(skipper, at(due * MINUTE), at(until * MINUTE), at(next * MINUTE), reason);
  const runs = (routine: Routine) => agents.listRuns(routine.agentId, routine.id, 100, true);
  await step("skip one", () => skip(15, 15, 30));
  await step("skip one rows", () => [trigger(skipper), runs(skipper)]);
  await step("skip more", () => skip(30, 60, 75));
  await step("skip more rows", () => [trigger(skipper), runs(skipper)]);
  await step("skip gap", () => skip(90, 105, 120));
  await step("skip other reason", () => skip(120, 120, 135, "Another reason"));
  await step("skip empty reason", () => skip(135, 135, 150, ""));
  await step("skip empty reason more", () => skip(150, 150, 165, ""));
  await step("skip many", () => skip(165, 165 + 15 * 1200, 180 + 15 * 1200, "Another reason"));
  await step("skip after many", () => skip(180 + 15 * 1200, 180 + 15 * 1200, 195 + 15 * 1200, "Another reason"));
  await step("skip rows", () => [trigger(skipper), runs(skipper)]);
  await step("skip hidden rows", () => agents.listRuns("skip", skipper.id));
  await step("skip same time", () => skip(165, 180, 195, "Third"));

  const history = await step("history", () => create("history", "history", quarter));
  const seed = (id: string, minute: number, missed: number | null, error: string | null) =>
    execute(
      `INSERT INTO projection_routine_runs(run_id, routine_id, agent_id, trigger_id, run_kind, scheduled_for,
         routine_name, instruction, status, error, missed_count, missed_until, created_at, updated_at, last_event_sequence)
       VALUES (?, ?, 'history', ?, 'scheduled', ?, 'n', 'i', ?, ?, ?, NULL, ?, ?, 0)`,
      id,
      history.id,
      history.trigger.id,
      iso(minute * MINUTE),
      missed === null ? "succeeded" : "cancelled",
      error,
      missed,
      iso(Math.min(minute, 31) * MINUTE),
      iso(minute * MINUTE),
    );
  const before = (runId: string) => {
    const run = agents.run(runId);
    return run ? agents.skippedBefore(run) : null;
  };
  for (let index = 0; index < 30; index += 1)
    seed(`seed-${String(index).padStart(2, "0")}`, index, index + 1, `r${index}`);
  await step("skipped before", () => before("seed-20"));
  await step("skipped before many", () => before("seed-25"));
  await step("skipped before first", () => before("seed-00"));
  seed("seed-30", 30, null, null);
  seed("seed-31", 31, 2, null);
  seed("seed-32", 32, null, null);
  await step("skipped before stop", () => before("seed-32"));
  await step("skipped same time", () => before("seed-31"));

  const catchUp = async (name: string, routine: () => Routine, prepare?: (routine: Routine) => void) => {
    const made = await step(`catch up ${name}`, routine);
    await step(`catch up ${name} prepare`, () => prepare?.(made));
    return made;
  };
  connection.exec(
    "UPDATE projection_agent_routines SET active = 0; UPDATE projection_channel_routines SET active = 0;",
  );
  const onceAt = (time: string): RoutineSchedule => ({ kind: "once", date: "2026-06-10", time });
  const caught = [
    await catchUp("every", () => create("up", "every", quarter)),
    await catchUp(
      "ran",
      () => create("up", "ran", quarter),
      (routine) => agents.createRun(routine, routine.trigger.id, "scheduled", iso(30 * MINUTE)),
    ),
    await catchUp(
      "ran last",
      () => create("up", "ran last", { kind: "hourly", minute: 0 }),
      (routine) => agents.createRun(routine, routine.trigger.id, "scheduled", iso(2 * HOUR)),
    ),
    await catchUp("run once", () => create("up", "run once", quarter, { missedPolicy: "run-once" })),
    await catchUp("run once single", () =>
      create("up", "run once single", { kind: "hourly", minute: 45 }, { missedPolicy: "run-once" }),
    ),
    await catchUp(
      "advanced too far",
      () => create("up", "too far", quarter),
      (routine) => agents.advanceTrigger(routine.id, routine.trigger.id, iso(9 * DAY)),
    ),
    await catchUp("not due", () => create("up", "not due", DAILY)),
    await catchUp("once", () => create("up", "once", onceAt("10:30"))),
    await catchUp("once run-once", () => create("up", "once run-once", onceAt("10:31"), { missedPolicy: "run-once" })),
    await catchUp(
      "once ran",
      () => create("up", "once ran", onceAt("10:32")),
      (routine) => agents.createRun(routine, routine.trigger.id, "scheduled", iso(32 * MINUTE)),
    ),
    await catchUp("once ahead", () => create("up", "once ahead", onceAt("23:30"))),
    await catchUp("deleted run", () => create("up", "paused", quarter, { active: false })),
  ];
  const caughtUp = () => caught.map((routine) => [agents.get("up", routine.id), runs(routine)]);
  const chatCatchUp = await step("catch up channel", () => createIn("c2", "catch up", quarter));
  await step("skip missed held", () =>
    agents.skipMissed(at(2 * HOUR + MINUTE), { since: at(0), until: at(3 * HOUR), restart: true }),
  );
  await step("skip missed held rows", caughtUp);
  await step("skip missed", () => agents.skipMissed(at(2 * HOUR + MINUTE)));
  await step("skip missed rows", caughtUp);
  await step("skip missed again", () => agents.skipMissed(at(2 * HOUR + MINUTE)));
  await step("skip missed held part", () =>
    agents.skipMissed(at(5 * HOUR), { since: at(2 * HOUR), until: at(2 * HOUR + 30 * MINUTE) }),
  );
  await step("skip missed long", () => agents.skipMissed(at(20 * DAY)));
  await step("skip missed long rows", caughtUp);
  await step("skip missed channel", () => channels.skipMissed(at(3 * HOUR)));
  await step("skip missed channel rows", () => [
    channels.get("c2", chatCatchUp.id),
    channels.listRuns("c2", chatCatchUp.id, 5, true),
  ]);
  await step("skip channel occurrence", () =>
    channels.skipOccurrences(chatCatchUp, at(3 * HOUR + 15 * MINUTE), at(4 * HOUR), at(4 * HOUR + 15 * MINUTE), "Open"),
  );

  const imported: ImportedRoutineRun[] = [
    {
      kind: "scheduled",
      scheduledFor: iso(HOUR),
      routineName: "Old name",
      instruction: "Old é",
      status: "succeeded",
      error: null,
      missed: { count: 4, until: iso(2 * HOUR) },
      createdAt: iso(HOUR),
      updatedAt: iso(2 * HOUR),
    },
    {
      kind: "manual",
      source: "webhook",
      scheduledFor: iso(3 * HOUR),
      routineName: "Old name",
      instruction: "Old",
      status: "failed",
      error: "bad \u0000",
      createdAt: iso(3 * HOUR),
      updatedAt: iso(3 * HOUR),
    },
  ];
  const target = await step("import target", () => create("import", "target"));
  await step("import", () => agents.importRuns("import", target.id, imported).length);
  await step("import none", () => agents.importRuns("import", target.id, []));
  await step("import missing", () => agents.importRuns("import", "nope", imported));
  await step("import rows", () => agents.listRuns("import", target.id, 50, true));

  const hidden = await step("hidden", () => create("hidden", "hidden"));
  await step("hidden worked", () => create("hidden-worked", "worked"));
  await step("pause hidden", () =>
    agents.pauseForAgentsHiddenBeforeWork(["hidden", "hidden-worked", "nobody"], at(DAY)),
  );
  await step("pause hidden again", () => agents.pauseForAgentsHiddenBeforeWork(["hidden"], at(2 * DAY)));
  await step("pause hidden none", () => agents.pauseForAgentsHiddenBeforeWork([], at(DAY)));
  await step("pause hidden routine", () => agents.get("hidden", hidden.id));

  await step("duplicate prepare", () => {
    agents.saveRecord("source", undefined, recordInput("hook", hook("cipher")), at(0));
    create("source", "old", DAILY, { limitPolicy: "skip", runIn: "thread", checkScript: "a.sh" });
    agents.create({ ...input("source", "paused", quarter), active: false }, at(MINUTE));
    const late = agents.create(input("source", "past once", onceAt("12:00")), at(2 * MINUTE));
    agents.update({ agentId: "source", routineId: late.id, active: false }, at(3 * MINUTE));
  });
  const copies = await step("duplicate", () => agents.duplicate("source", "copy", at(DAY)));
  await step("duplicate past once", () => {
    agents.create(input("source 2", "ran", DAILY), at(MINUTE));
    create("source 2", "once", onceAt("12:00"));
    return agents.duplicate("source 2", "copy 2", at(DAY));
  });
  await step("duplicate past once left nothing", () => agents.list("copy 2"));
  await step("duplicate count", () => copies.length);
  await step("duplicate none", () => agents.duplicate("nobody", "copy", at(DAY)));
  await step("duplicate into full", () => agents.duplicate("source", "full", at(DAY)));
  await step("duplicate list", () => unordered(agents.listRecords("copy")));

  await step("delete other owner", () => agents.delete("a1", worker.id));
  await step("delete", () => agents.delete("work", worker.id));
  await step("delete again", () => agents.delete("work", worker.id));
  await step("deleted runs", () => agents.listRuns("work", worker.id));
  const doomed = await step("doomed hook", () =>
    agents.saveRecord("w2", undefined, recordInput("doomed", hook("cipher")), at(0)),
  );
  await step("doomed receive", () => agents.receiveWebhook("w2", doomed.id, event("d1", "{}")));
  await step("doomed delete", () => agents.delete("w2", doomed.id));
  await step("doomed receipts", () => webhooks.listReceipts("agent", doomed.id, 5));
  await step("channel delete", () => channels.delete("c2", chat.id));
  await step("channel delete missing", () => channels.delete("c2", "nope"));

  const flow = await step("flow routine", () => create("f1", "flow"));
  const link = (from: string, to: string, instruction?: string) =>
    flows.createLink(
      "f1",
      { routineId: flow.id, fromAgentId: from, toAgentId: to, ...(instruction === undefined ? {} : { instruction }) },
      iso(tick++ * MINUTE),
    );
  let tick = 0;
  await step("link", () => link("f1", "b", "  Send é to b \u00a0"));
  await step("link b c", () => link("b", "c"));
  await step("link b d", () => link("b", "d"));
  await step("link c e", () => link("c", "e"));
  await step("link d e", () => link("d", "e"));
  await step("link same", () => link("b", "b"));
  await step("link into owner", () => link("b", "f1"));
  await step("link not on path", () => link("z", "b"));
  await step("link duplicate", () => link("b", "c"));
  await step("link cycle", () => link("e", "b"));
  await step("link missing routine", () =>
    flows.createLink("f1", { routineId: "nope", fromAgentId: "f1", toAgentId: "b" }, iso(0)),
  );
  await step("links", () => flows.linksForRoutines([flow.id, "nope"]));
  await step("links none", () => flows.linksForRoutines([]));
  const firstLink = () => flows.linksForRoutines([flow.id])[0]?.id ?? "";
  const linkTo = (from: string, to: string) =>
    flows.linksForRoutines([flow.id]).find((entry) => entry.fromAgentId === from && entry.toAgentId === to)?.id ?? "";
  await step("link get", () => flows.link(firstLink()));
  await step("link get missing", () => flows.link("nope"));
  await step("link instruction", () => flows.updateLinkInstruction(firstLink(), "\u2003 New 🚀 text\n"));
  await step("link instruction missing", () => flows.updateLinkInstruction("nope", "x"));
  await step("flow owner", () => [flows.routineOwner(flow.id), flows.routineOwner("nope")]);
  await step("flow touching", () => ["b", "f1", "e", "z"].map((agent) => flows.routineIdsTouching(agent)));
  await step("unlink one path", () => flows.deleteLink(linkTo("b", "c")));
  await step("unlink stranded", () => flows.deleteLink(linkTo("f1", "b")));
  await step("unlink missing", () => flows.deleteLink("nope"));
  await step("links after", () => flows.linksForRoutines([flow.id]));
  await step("unlink without owner", () => {
    connection.exec("PRAGMA foreign_keys = OFF");
    for (const [id, from, to] of [
      ["orphan-1", "x", "y"],
      ["orphan-2", "y", "z"],
    ] as const) {
      execute("INSERT INTO routine_flow_links VALUES (?, 'orphan', ?, ?, '', ?)", id, from, to, iso(0));
    }
    connection.exec("PRAGMA foreign_keys = ON");
    return [flows.deleteLink("orphan-1"), flows.linksForRoutines(["orphan"])];
  });
  await step("link fill", () => {
    for (let index = 0; index < 50; index += 1) link("f1", `target-${index}`);
  });
  await step("link over limit", () => link("f1", "f1"));

  await step("position", () => {
    flows.savePosition("f1", "agent:b", 10, -20.5, iso(0));
    flows.savePosition("f1", "agent:é", 0.1, 1e21, iso(0));
    flows.savePosition("f1", "agent:b", 11, 5e-7, iso(MINUTE));
    return flows.positions("f1");
  });
  await step("position remove", () => {
    flows.removePosition("f1", "agent:b");
    flows.removePosition("f1", "nope");
    return flows.positions("f1");
  });
  await step("position none", () => flows.positions("nobody"));

  const flowRuns = await step("flow runs", () =>
    (
      [
        ["scheduled", flow.trigger.id],
        ["test", null],
        ["script", null],
      ] satisfies Array<[RoutineRunStart, string | null]>
    ).map(([kind, id], index) => agents.createRun(flow, id, kind, iso(index * HOUR))),
  );
  const flowRun = (index: number) => flowRuns[index]?.id ?? "";
  await step("flow run", () => flowRuns.map((run) => flows.run(run.id)));
  await step("flow run missing", () => flows.run("nope"));
  const addStep = (run: number, agentId: string, extra: { output?: string | null; error?: string | null } = {}) =>
    flows.addStep({ runId: flowRun(run), agentId, input: `In é ${agentId}`, status: "running", ...extra }, iso(tick++));
  const ownerStep = await step("step owner", () => addStep(0, "f1"));
  await step("step owner again", () => addStep(0, "f1"));
  await step("step b", () => addStep(0, "b", { output: "out", error: null }));
  await step("step failed", () =>
    flows.addStep({ runId: flowRun(1), agentId: "f1", input: "", status: "failed", error: "bad" }, iso(MINUTE)),
  );
  await step("step missing run", () =>
    flows.addStep({ runId: "nope", agentId: "f1", input: "", status: "failed" }, iso(MINUTE)),
  );
  await step("step bad status", () =>
    flows.addStep({ runId: flowRun(2), agentId: "f1", input: "", status: raw('"other"') }, iso(MINUTE)),
  );
  const stepId = ownerStep?.id ?? "";
  await step("step delivery", () => {
    flows.attachDelivery(stepId, "flow-delivery", iso(MINUTE));
    flows.attachDelivery("nope", "flow-delivery-2", iso(MINUTE));
    return flows.stepForDelivery("flow-delivery");
  });
  await step("step delivery missing", () => flows.stepForDelivery("nope"));
  await step("steps running", () => flows.runningSteps());
  await step("step settle", () => flows.settleStep(stepId, "succeeded", "Out é\u2028", null, iso(HOUR)));
  await step("step settle again", () => flows.settleStep(stepId, "failed", null, "late", iso(HOUR)));
  await step("step settle missing", () => flows.settleStep("nope", "failed", null, null, iso(HOUR)));
  await step("steps", () => flows.steps(flowRun(0)));
  await step("steps none", () => flows.steps("nope"));
  await step("steps pending handoff", () => [
    unordered(flows.runIdsWithPendingHandoff(iso(0))),
    flows.runIdsWithPendingHandoff(iso(DAY)),
  ]);
  await step("runs without owner step", () => {
    agents.updateRunStatus(flowRun(2), "succeeded");
    agents.updateRunStatus(flowRun(1), "cancelled");
    return [
      unordered(flows.endedRunsWithoutOwnerStep(iso(-DAY))),
      flows.endedRunsWithoutOwnerStep("2999-01-01T00:00:00.000Z"),
    ];
  });

  const slack: RoutineResultDestination = {
    connectionId: "m1",
    platform: "slack",
    connectionName: "Work é",
    placeId: "C1",
    placeName: "#general 🚀",
  };
  await step("result none", () => results.runsWithoutDelivery(iso(-DAY)));
  await step("result owner", () => [results.routineOwner(flow.id), results.routineOwner("nope")]);
  await step("result destination none", () => results.destination(flow.id));
  await step("result set", () => results.setDestination(flow.id, slack, iso(0)));
  await step("result change", () =>
    results.setDestination(flow.id, { ...slack, platform: "whatsapp-agent", placeId: "" }, iso(1)),
  );
  await step("result bad connection", () => results.setDestination(flow.id, { ...slack, connectionId: "x" }, iso(1)));
  await step("result missing routine", () => results.setDestination("nope", slack, iso(1)));
  await step("result clear nothing", () => results.setDestination("nope", null, iso(1)));
  agents.attachDelivery(flowRun(2), "result-delivery");
  agents.updateRunStatus(flowRun(2), "succeeded");
  const pending = await step("result runs", () => results.runsWithoutDelivery(iso(-DAY)));
  await step("result runs later", () => results.runsWithoutDelivery("2999-01-01T00:00:00.000Z"));
  const [ended] = pending;
  if (!ended) throw new Error("No run waits for a delivery.");
  const deliver = (index: number, text: string | null) =>
    results.createDelivery({ ...ended, runId: flowRun(index), destination: slack }, text, iso(index * MINUTE));
  await step("result delivery", () => deliver(0, "Text é 🚀\u2028 \u0000"));
  await step("result delivery quiet", () => deliver(1, null));
  await step("result delivery empty", () => deliver(2, ""));
  await step("result delivery again", () => deliver(2, "again"));
  await step("result due", () => results.due(iso(HOUR)));
  await step("result due early", () => results.due(iso(-HOUR)));
  await step("result next", () => results.nextAttemptAt());
  await step("result claim", () => [
    results.claim(flowRun(0), iso(HOUR)),
    results.claim(flowRun(0), iso(HOUR)),
    results.claim("nope", iso(HOUR)),
  ]);
  await step("result retry", () => {
    results.retryAt(flowRun(0), iso(2 * HOUR), iso(HOUR));
    return [results.nextAttemptAt(), results.due(iso(2 * HOUR)).length, results.claim(flowRun(0), iso(2 * HOUR))];
  });
  await step("result sent", () => results.markSent(flowRun(0), iso(3 * HOUR)));
  await step("result claim 2", () => results.claim(flowRun(2), iso(3 * HOUR)));
  await step("result end", () => results.end(flowRun(2), "failed", "refused", iso(3 * HOUR)));
  await step("result deliveries", () => results.deliveries(flow.id));
  await step("result deliveries none", () => results.deliveries("nope"));
  await step("result delivery owner", () => [results.deliveryOwner(flowRun(0)), results.deliveryOwner("nope")]);
  await step("result resend", () => [
    results.resend(flowRun(2), iso(4 * HOUR)),
    results.resend(flowRun(0), iso(4 * HOUR)),
    results.resend("nope", iso(4 * HOUR)),
  ]);
  await step("result interrupt", () => {
    results.claim(flowRun(2), iso(4 * HOUR));
    return [results.interruptSending(iso(5 * HOUR)), results.interruptSending(iso(5 * HOUR))];
  });
  await step("result clear", () => {
    results.resend(flowRun(2), iso(6 * HOUR));
    results.setDestination(flow.id, null, iso(7 * HOUR));
    return [results.destination(flow.id), results.deliveries(flow.id), results.nextAttemptAt()];
  });
  execute("UPDATE routine_result_deliveries SET platform = 'fax', reason = 'odd' WHERE run_id = ?", flowRun(2));
  await step("result unknown values", () => results.deliveries(flow.id));

  const soon: RoutineSchedule = { kind: "interval", amount: 30, unit: "minutes", anchorAt: iso(0) };
  await step("time of the computer", () => {
    const made = agents.create(input("now", "soon", soon));
    agents.update({ agentId: "now", routineId: made.id, schedule: soon });
    const linked = flows.createLink("now", { routineId: made.id, fromAgentId: "now", toAgentId: "b" });
    const run = agents.createRun(made, null, "test", iso(0));
    const added = flows.addStep({ runId: run.id, agentId: "now", input: "", status: "running" });
    flows.settleStep(added?.id ?? "", "skipped", null, null);
    flows.savePosition("now", "agent:now", 0, 0);
    results.setDestination(made.id, slack);
    results.createDelivery({ ...ended, runId: run.id, destination: slack }, "Now");
    execute("UPDATE routine_result_deliveries SET expires_at = NULL WHERE run_id = ?", run.id);
    return [
      agents.getRecord("now", made.id),
      agents.saveRecord("now", made.id, recordInput("hook", hook("cipher"))),
      linked,
      flows.steps(run.id),
      results.claim(run.id),
    ];
  });

  await step("rollback", () => {
    connection.exec("BEGIN IMMEDIATE");
    const made = create("rolled", "back");
    agents.createRun(made, made.trigger.id, "scheduled", iso(0));
    flows.createLink("rolled", { routineId: made.id, fromAgentId: "rolled", toAgentId: "b" }, iso(0));
    connection.exec("ROLLBACK");
    return [agents.list("rolled"), agents.run(made.id), flows.linksForRoutines([made.id])];
  });
  await step("refusal inside a transaction", () => {
    connection.exec("BEGIN IMMEDIATE");
    try {
      flows.createLink("f1", { routineId: flow.id, fromAgentId: "f1", toAgentId: "f1" }, iso(0));
    } finally {
      connection.exec("ROLLBACK");
    }
  });
  await step("no open transaction", () => connection.isTransaction);

  const longPointer = (bytes: number) => `/${"é".repeat((bytes - 2) / 2)}a`;
  for (const bytes of [2048, 2050, 3000]) {
    await step(`filter pointer of ${bytes} bytes`, () => {
      const filters = [{ pointer: longPointer(bytes), value: 1 }];
      const { id } = agents.saveRecord("pointers", undefined, recordInput("long", hook("s", null, filters)), at(0));
      return [id, agents.listRecords("pointers").length];
    });
  }
  const NUMBERS = [
    939.3146848307513, 125.69608379162689, 1e20, 1e21, -389310960192233340000, 18446744073709552000,
    0.000004045914621092379, -1e-7, 0.1, 5e-324, 1.7976931348623157e308, 9007199254740994, -0, 100,
  ];
  const decimals = Array.from({ length: 300 }, (_, index) => Math.sin(index + 1) * 10 ** ((index % 24) - 8));
  await step("position numbers", () => {
    for (const [index, value] of [...NUMBERS, ...decimals].entries()) {
      flows.savePosition("numbers", `node-${index}`, value, -value, iso(0));
    }
    return flows.positions("numbers");
  });
  await step("filter numbers", () => {
    const filters = [...NUMBERS, ...decimals.slice(0, 100)].map((value, index) => ({ pointer: `/${index}`, value }));
    const made = agents.saveRecord("numbers", undefined, recordInput("numbers", hook("s", null, filters)), at(0));
    const saved = agents.saveRecord("numbers", made.id, recordInput("numbers", hook("s", null, filters)), at(1));
    const data = JSON.stringify(filters.map(({ value }) => value));
    return [saved, agents.receiveWebhook("numbers", saved.id, event("numbers", data))];
  });
  await step("schedule numbers", () => {
    const schedule = raw<RoutineSchedule>(`{"kind":"daily","time":"09:00","extra":${JSON.stringify(NUMBERS)}}`);
    const made = create("numbers", "schedule", schedule);
    return agents.update({ agentId: "numbers", routineId: made.id, schedule }, at(1));
  });

  const HALF = "\ud83d";
  const morning = (day: number) => at(day * DAY - HOUR);
  const halved = await step("half emoji routine", () => create("half", "half"));
  await step("half emoji link", () => {
    const made = flows.createLink(
      "half",
      { routineId: halved.id, fromAgentId: "half", toAgentId: "b", instruction: ` ${HALF} ` },
      iso(0),
    );
    return [made, flows.link(made.id), flows.updateLinkInstruction(made.id, `${HALF}!`)];
  });
  await step("half emoji link agents", () =>
    flows.createLink("half", { routineId: halved.id, fromAgentId: "half", toAgentId: `t${HALF}` }, iso(0)),
  );
  const halfRun = await step("half emoji run", () => agents.createRun(halved, null, "test", iso(0)));
  const eventsOf = (routineId: string) =>
    connection.prepare("SELECT event_type FROM orchestration_events WHERE aggregate_id = ?").all(routineId).length;
  for (const error of [HALF, HALF, "\ufffd", "\ufffd", `\ude00${HALF}\ude00`]) {
    await step(`half emoji status ${JSON.stringify(error)}`, () => [
      agents.updateRunStatus(halfRun.id, "failed", error),
      eventsOf(halved.id),
    ]);
  }
  for (const [day, reason] of [HALF, HALF, "\ufffd", "\ufffd"].entries()) {
    await step(`half emoji skip ${day}`, () => {
      agents.skipOccurrences(halved, morning(day), morning(day), morning(day + 1), reason);
      return [agents.listRuns("half", halved.id, 9, true), eventsOf(halved.id)];
    });
  }

  await step("limit policy null", () => create("nulls", "null", DAILY, { limitPolicy: raw("null") }));
  await step("limit policy null once", () => {
    const schedule: RoutineSchedule = { kind: "once", date: "2026-07-01", time: "10:00" };
    return create("nulls", "null", schedule, { limitPolicy: raw("null") });
  });
  await step("limit policy null in a channel", () => {
    const { agentId: _agent, ...fields } = input("", "null", DAILY);
    return channels.create({ ...fields, channelId: "c3", limitPolicy: raw("null") }, at(0));
  });
  for (const [x, y] of [
    [Number.NaN, 1],
    [1, Number.NaN],
    [Number.POSITIVE_INFINITY, 1],
  ] as const) {
    await step(`position ${x} ${y}`, () => flows.savePosition("odd", "agent:odd", x, y, iso(0)));
    await step("position odd", () => flows.positions("odd"));
  }
  await step("half emoji more runs", () => {
    for (let index = 0; index < 60; index += 1) agents.createRun(halved, null, "test", iso(index * MINUTE));
  });
  for (const limit of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, undefined]) {
    await step(`runs limit ${limit}`, () => agents.listRuns("half", halved.id, limit, true).length);
  }

  const damaged = (name: string, sql: string, run: () => unknown) =>
    step(name, () => {
      connection.exec("PRAGMA ignore_check_constraints = ON; BEGIN IMMEDIATE");
      try {
        execute("UPDATE projection_agent_routines SET active = 0 WHERE agent_id <> 'damaged'");
        connection.exec(sql);
        return run();
      } finally {
        connection.exec("ROLLBACK; PRAGMA ignore_check_constraints = OFF");
      }
    });
  const hurt = await step("damaged", () => create("damaged", "damaged"));
  const hurtRun = await step("damaged run", () => agents.createRun(hurt, null, "test", iso(0)));
  const setRun = (values: string) => `UPDATE projection_routine_runs SET ${values} WHERE run_id = '${hurtRun.id}'`;
  const setTrigger = (values: string) =>
    `UPDATE projection_routine_triggers SET ${values} WHERE routine_id = '${hurt.id}'`;
  const setHurt = (values: string) => `UPDATE projection_agent_routines SET ${values} WHERE routine_id = '${hurt.id}'`;
  const hurtRows = () => [agents.get("damaged", hurt.id), agents.listRuns("damaged", hurt.id, 9, true)];
  for (const offset of [0, 2 * DAY]) {
    await damaged(`damaged zone skip ${offset}`, setHurt("timezone = 'Mars/X'"), () => agents.skipMissed(at(offset)));
  }
  await damaged("damaged zone update", setHurt("timezone = 'Mars/X'"), () =>
    agents.update({ agentId: "damaged", routineId: hurt.id, name: "again" }, at(0)),
  );
  await damaged("damaged active", setHurt("active = 1.5"), () => [hurtRows(), agents.getRecord("damaged", hurt.id)]);
  for (const count of ["2.5", "3", "3.0", "'x'"]) {
    await damaged(`damaged missed count ${count}`, setRun(`missed_count = ${count}`), hurtRows);
    const skippedRun = `missed_count = ${count}, run_kind = 'scheduled', run_source = NULL`;
    await damaged(`damaged skipped before ${count}`, setRun(skippedRun), () =>
      agents.skippedBefore({ ...hurtRun, id: "later", createdAt: "2999-01-01T00:00:00.000Z" }),
    );
  }
  await damaged("damaged skipped again", "", () => {
    agents.skipOccurrences(hurt, morning(1), morning(1), morning(2), "Busy");
    execute("UPDATE projection_routine_runs SET missed_count = 1.5 WHERE routine_id = ? AND error = 'Busy'", hurt.id);
    agents.skipOccurrences(hurt, morning(2), morning(2), morning(3), "Busy");
    return hurtRows();
  });
  await damaged("damaged sequence", setTrigger("last_event_sequence = 1.5"), () => {
    agents.advanceTrigger(hurt.id, hurt.trigger.id, iso(9 * DAY));
    return [
      hurtRows(),
      connection.prepare("SELECT command_id FROM orchestration_events ORDER BY sequence DESC LIMIT 1").all(),
    ];
  });
  for (const next of [
    "2026-06-10 09:00:00Z",
    "2026-06-10T09:00:00Z",
    "2026-06-10T09:00:00.5Z",
    "2026-06-10T11:00:00.123456+02:00",
    "2026-06-10",
    "Wed, 10 Jun 2026 09:00:00 GMT",
    "odd",
    "",
  ]) {
    await damaged(`damaged next run ${next}`, setTrigger(`next_run_at = '${next}'`), () => {
      agents.skipMissed(at(3 * DAY));
      return hurtRows();
    });
  }
  await damaged("damaged last run", setRun(`trigger_id = '${hurt.trigger.id}', scheduled_for = '2999'`), () => {
    agents.skipMissed(at(3 * DAY));
    return hurtRows();
  });

  const zoned = await step("zoned listener", () =>
    agents.saveRecord("w3", undefined, recordInput("zoned", hook("cipher", "push", FILTERS)), at(0)),
  );
  for (const receivedAt of [
    "2026-06-10T10:00:00",
    "2026-06-10",
    "2026-06-10T10:00:00.5Z",
    "2026-06-10T10:00:00+02:00",
    "odd",
  ]) {
    await step(`receive at ${receivedAt}`, () =>
      agents.receiveWebhook("w3", zoned.id, event(`at ${receivedAt}`, matching, { receivedAt })),
    );
  }
  await step("receive without data", () => {
    const { data: _data, ...rest } = event("no data", "{}");
    return agents.receiveWebhook("w3", zoned.id, raw(JSON.stringify(rest)));
  });
  for (const limit of [1.5, 1, -1, Number.NaN]) {
    await step(`receipts limit ${limit}`, () => webhooks.listReceipts("agent", zoned.id, limit));
  }
  for (const receivedAt of ["June 1, 2026", "2026-06-10 10:00Z", "odd"]) {
    const sql = `UPDATE projection_webhook_receipts SET received_at = '${receivedAt}' WHERE delivery_id = 'at 2026-06-10'`;
    await damaged(`receipt at ${receivedAt}`, sql, () => webhooks.listReceipts("agent", zoned.id, 9));
  }

  await damaged("result attempts and dates", "", () => {
    const destination = { ...ended, runId: hurtRun.id, destination: slack };
    results.createDelivery(destination, "Text", "2026-06-10T10:00:00.5Z");
    execute("UPDATE routine_result_deliveries SET attempts = 1.5 WHERE run_id = ?", hurtRun.id);
    return [results.deliveries(ended.routineId), results.due("9999"), results.resend(hurtRun.id, "2026-06-10 10:00Z")];
  });

  const stored = await step("stored", () => create("broken", "broken", quarter));
  const change = (json: string) =>
    execute("UPDATE projection_routine_triggers SET schedule_json = ? WHERE routine_id = ?", json, stored.id);
  for (const json of [
    '{"kind":"custom","expression":"* * * * *"}',
    '{"kind":"interval","amount":1,"unit":"minutes","anchorAt":"2026-06-01T00:00:00.000Z"}',
    '{"kind":"custom","expression":"0 0 1 1 1-9"}',
  ]) {
    await step(`stored schedule ${json}`, () => {
      change(json);
      return agents.get("broken", stored.id);
    });
    await step("stored schedule update", () =>
      agents.update({ agentId: "broken", routineId: stored.id, name: "again" }, at(DAY)),
    );
    await step("stored schedule resume", () => {
      agents.update({ agentId: "broken", routineId: stored.id, active: false }, at(DAY));
      return agents.update({ agentId: "broken", routineId: stored.id, active: true }, at(DAY));
    });
  }
  await step("stored skip missed", () => agents.skipMissed(at(DAY)));
  for (const json of ['{"kind":"other"}', "[]", "null"]) {
    await step(`stored broken ${json}`, () => {
      change(json);
      return agents.get("broken", stored.id);
    });
    await step("stored broken list", () => agents.listRecords("broken"));
    await step("stored broken due", () => agents.due(at(2 * DAY), ["schedules"]).length);
  }
};
