import { AT, deliveryRow, legacyState, messageRow, writeLegacy } from "./legacy";
import type { Answer } from "./reads";
import { agent, type Part, routine, Session, USER } from "./session";

type Fields = Readonly<Record<string, Answer>>;
interface Mail {
  readonly id: string;
  readonly from: string | Fields;
  readonly to: readonly string[];
  readonly key?: string;
  readonly message?: Fields;
  readonly delivery?: Fields;
  readonly each?: Readonly<Record<string, Fields>>;
}
interface Case {
  readonly mail: readonly Mail[];
  readonly keys?: Readonly<Record<string, string>>;
  readonly turns?: readonly string[];
  readonly tasks?: readonly string[];
  readonly channels?: readonly string[];
  readonly links?: readonly string[];
  readonly provider?: boolean;
}

const LINK = { linkId: "link-1", authorId: "a", authorName: "A", platformMessageId: "p-1" };
const at = (second: number) => AT.replace("07.000Z", `${String(second).padStart(2, "0")}.000Z`);
const done = (turnId: string | null) => ({ status: "completed", turnId });
const running = (turnId: string) => ({ status: "running", turnId });
const answer = (replyToMessageId: string) => ({ replyToMessageId, expectsReply: false });
const before = (...previousTurnIds: string[]) => ({
  resumeAfterUsageLimit: { turnId: previousTurnIds.at(-1) ?? "", workSteps: "Step", previousTurnIds },
});
const plan = (turnIds: string[], queued = false) => ({ planContinuation: { turnIds, ...(queued ? { queued } : {}) } });

const REQUEST = { id: "req", from: "alpha", to: ["beta", "gamma"], key: "agent:alpha:alpha-1:0" };
const REPLY = { id: "reply", from: "beta", to: ["alpha"], key: "agent:beta:beta-1:0", message: answer("req") };
const heldWith = (later: Mail, gamma: Fields = running("gamma-1"), more: Fields = {}): Case => ({
  mail: [
    { ...REQUEST, message: { createdAt: at(1), ...more }, each: { beta: done("beta-1"), gamma } },
    REPLY,
    later,
    { id: "next", from: "user", to: ["alpha"] },
  ],
  turns: ["alpha-1", "alpha-2", "beta-1", "gamma-1"],
  tasks: ["task-1"],
});
const LATER = { id: "later", from: "user", to: ["alpha"], delivery: { ...done("alpha-2"), createdAt: at(5) } };

const HELD: Readonly<Record<string, Case>> = {
  "held reply": heldWith({ ...LATER, to: ["beta"] }),
  "held reply after a later turn": heldWith(LATER),
  "held reply after an earlier turn": heldWith({ ...LATER, delivery: { ...LATER.delivery, createdAt: at(0) } }),
  "held reply after a turn of the same time": heldWith({ ...LATER, delivery: { ...LATER.delivery, createdAt: at(1) } }),
  "held reply after a steered turn": heldWith({ ...LATER, delivery: { ...LATER.delivery, steeredAt: at(5) } }),
  "held reply in a running turn": heldWith({ ...LATER, delivery: { ...running("alpha-2"), createdAt: at(5) } }),
  "held reply after a turn without id": heldWith({ ...LATER, delivery: { ...done(null), createdAt: at(5) } }),
  "held reply after a turn of another lane": heldWith({ ...LATER, message: { taskId: "task-1" } }),
  "reply after the teammate stopped": heldWith({ ...LATER, to: ["beta"] }, { status: "failed", turnId: "gamma-1" }),
  "held reply between own reports": {
    ...heldWith({ ...LATER, to: ["beta"] }),
    mail: [
      { ...REQUEST, message: { createdAt: at(1) }, each: { beta: done("beta-1"), gamma: running("gamma-1") } },
      { id: "first", from: "alpha", to: ["alpha"], message: { senderTaskId: "task-1", expectsReply: false } },
      REPLY,
      { id: "second", from: "alpha", to: ["alpha"], message: { senderTaskId: "task-1", expectsReply: false } },
    ],
  },
  "reply of a waiting messaging request": {
    mail: [
      { ...REQUEST, message: { createdAt: at(1) }, each: { beta: done("beta-1"), gamma: running("gamma-1") } },
      { ...REPLY, message: { ...answer("req"), messagingReturn: LINK } },
      {
        id: "link next",
        from: "beta",
        to: ["alpha"],
        message: { messagingReturn: { ...LINK, platformMessageId: "p-2" } },
      },
      {
        id: "waits",
        from: "beta",
        to: ["gamma"],
        message: { messagingReturn: LINK },
        delivery: plan(["gamma-0"], true),
      },
      { id: "gamma link", from: "beta", to: ["gamma"], message: { messagingReturn: LINK } },
    ],
    links: ["link-1"],
    turns: ["alpha-1", "beta-1", "gamma-1"],
  },
};

const holding = (work: Fields, provider = false, more: readonly Mail[] = []): Case => ({
  mail: [
    {
      id: "req",
      from: "alpha",
      to: ["beta"],
      key: "agent:alpha:alpha-1:0",
      message: { senderTaskId: "task-1" },
      delivery: done("beta-1"),
    },
    {
      id: "work",
      from: "beta",
      to: ["beta"],
      message: { taskId: "task-b", heldRequestIds: ["req", "req"], expectsReply: false },
      delivery: work,
    },
    {
      id: "work again",
      from: "beta",
      to: ["beta"],
      message: { taskId: "task-b", heldRequestIds: ["req"], expectsReply: false },
      delivery: done("beta-0"),
    },
    ...more,
  ],
  tasks: ["task-1", "task-b"],
  turns: ["alpha-1", "beta-1", "beta-2", "beta-5"],
  provider,
});
const REPORT = {
  id: "report",
  from: "beta",
  to: ["beta"],
  message: { senderTaskId: "task-b", heldRequestIds: ["req"], expectsReply: false },
  delivery: done("beta-5"),
};
const TOLD = {
  id: "told",
  from: "beta",
  to: ["alpha"],
  key: "agent:beta:beta-5:0",
  message: { expectsReply: false },
};

const HOLDING: Readonly<Record<string, Case>> = {
  "request held by work": holding(running("beta-2")),
  "request held by queued work": holding({}),
  "request held by ended work": holding(done("beta-2")),
  "request held in the provider": holding(done("beta-2"), true),
  "request answered while held": holding(running("beta-2"), true, [
    { id: "reply", from: "beta", to: ["alpha"], message: answer("req") },
  ]),
  "request held beside other work": holding(done("beta-2"), false, [
    { id: "user work", from: "user", to: ["beta"], message: { senderTaskId: "task-b" }, delivery: running("beta-2") },
    { id: "gamma work", from: "gamma", to: ["beta"], message: { senderTaskId: "task-b" }, delivery: running("beta-5") },
    {
      id: "other task",
      from: "beta",
      to: ["gamma"],
      message: { senderTaskId: "task-1" },
      delivery: running("gamma-1"),
    },
  ]),
  "request held while a teammate works": holding(done("beta-2"), false, [
    { id: "asks", from: "beta", to: ["gamma"], message: { senderTaskId: "task-b" }, delivery: running("gamma-1") },
  ]),
  "request held by two tasks": holding(done("beta-2"), false, [
    {
      id: "second work",
      from: "beta",
      to: ["beta"],
      message: { taskId: "task-1", heldRequestIds: ["req"], expectsReply: false },
      delivery: running("beta-5"),
    },
  ]),
  "report without message": holding(done("beta-2"), false, [REPORT]),
  "report with message": holding(done("beta-2"), false, [REPORT, TOLD]),
  "report with message to another agent": holding(done("beta-2"), false, [REPORT, { ...TOLD, to: ["gamma"] }]),
  "report with reply to the report": holding(done("beta-2"), false, [REPORT, { ...TOLD, message: answer("report") }]),
  "report with reply to the request": holding(done("beta-2"), false, [REPORT, { ...TOLD, message: answer("req") }]),
  "report of a waiting turn": holding(done("beta-2"), false, [{ ...REPORT, delivery: running("beta-5") }, TOLD]),
  "report without turn": holding(done("beta-2"), false, [{ ...REPORT, delivery: done(null) }, TOLD]),
  "report of another request": holding(done("beta-2"), false, [
    { ...REPORT, message: { ...REPORT.message, heldRequestIds: ["other"] } },
    TOLD,
  ]),
  "request of the user": {
    mail: [
      { id: "req", from: "user", to: ["beta"], message: { senderTaskId: "task-1" }, delivery: done("beta-1") },
      { id: "side", from: "alpha", to: ["beta"], message: { senderTaskId: "task-1" }, delivery: running("beta-2") },
      { id: "work", from: "beta", to: ["beta"], message: { taskId: "task-b", heldRequestIds: ["req"] } },
    ],
    tasks: ["task-1", "task-b"],
  },
};

const twoAnswers = (first: Mail, second: Mail, keys: Readonly<Record<string, string>> = {}): Case => ({
  mail: [{ ...REQUEST, delivery: done("beta-1") }, first, second],
  turns: ["alpha-2", "alpha-3"],
  keys,
});
const ONE = { ...REPLY, id: "one", key: "agent:beta:beta-1:0", delivery: done("alpha-2") };
const TWO = { ...REPLY, id: "two", key: "agent:beta:beta-1:1", delivery: done("alpha-3") };

const ANSWERS: Readonly<Record<string, Case>> = {
  "second answer": twoAnswers(ONE, TWO),
  "second answer in the queue": twoAnswers(ONE, { ...TWO, delivery: {} }),
  "second answer in the same turn": twoAnswers(ONE, { ...TWO, delivery: done("alpha-2") }),
  "second answer after a failure note": twoAnswers(ONE, TWO, { "failed-request:x": "one" }),
  "second answer after a note without turn": twoAnswers({ ...ONE, delivery: done(null) }, TWO),
  "second answer after an open one": twoAnswers({ ...ONE, delivery: running("alpha-2") }, TWO),
  "second answer of another agent": twoAnswers(ONE, { ...TWO, from: "gamma" }),
  "second answer of the user": twoAnswers(ONE, { ...TWO, from: "user" }),
  "second answer to another request": twoAnswers(ONE, { ...TWO, message: answer("other") }),
  "second answer that asks": twoAnswers(ONE, { ...TWO, message: { replyToMessageId: "req" } }),
  "second answer after a question": twoAnswers({ ...ONE, message: { replyToMessageId: "req" } }, TWO),
  "answer with a short key": twoAnswers({ ...ONE, key: "single" }, { ...TWO, key: "two:parts" }),
  "answer to the answer of another agent": {
    mail: [
      { ...REQUEST, each: { beta: done("beta-1"), gamma: done("gamma-1") } },
      { ...ONE, from: "gamma" },
      { ...TWO, message: answer("one") },
    ],
    turns: ["alpha-2", "alpha-3"],
  },
  "answer to an answer": {
    mail: [
      { ...REQUEST, delivery: done("beta-1") },
      ONE,
      { id: "thanks", from: "alpha", to: ["beta"], message: answer("one") },
      { id: "again", from: "beta", to: ["alpha"], message: answer("thanks") },
    ],
    turns: ["alpha-2", "beta-1"],
  },
};

const USER_MAIL = { id: "ask", from: "user", to: ["alpha"] };
const ASKED = { id: "req", from: "alpha", to: ["beta"], key: "agent:alpha:alpha-1:0", delivery: running("beta-1") };
const SECOND = { id: "req two", from: "alpha", to: ["beta"], key: "agent:alpha:alpha-2:0", delivery: done("beta-2") };
const SECOND_REPLY = {
  id: "reply two",
  from: "beta",
  to: ["alpha"],
  message: answer("req two"),
  delivery: done("alpha-3"),
};
const EARLIER_TURNS = ["alpha-0", "alpha-1", "alpha-2", "alpha-3", "beta-1", "beta-2"];

const EARLIER: Readonly<Record<string, Case>> = Object.fromEntries(
  Object.entries({
    "direct turn": done("alpha-1"),
    "turn after a usage limit": { ...done("alpha-2"), ...before("alpha-0", "alpha-1") },
    "running turn after a usage limit": { ...running("alpha-2"), ...before("alpha-1") },
    "waiting turn after a usage limit": before("alpha-1"),
    "turn after a plan": { ...done("alpha-2"), ...plan(["alpha-0", "alpha-1"]) },
    "waiting plan": plan(["alpha-1"], true),
    "other turn": { ...done("alpha-9"), ...before("alpha-8"), ...plan(["alpha-7"]) },
  }).flatMap(([label, delivery]) =>
    Object.entries({
      user: {},
      messaging: { messaging: LINK },
      "messaging return": { sender: agent("gamma"), messagingReturn: LINK },
      channel: { channelId: "channel-1" },
      routine: { sender: routine("run-1") },
    }).map(([kind, message]) => [
      `${label} of ${kind}`,
      {
        mail: [
          { ...USER_MAIL, message, delivery },
          ASKED,
          { ...REPLY, delivery: done("alpha-2") },
          SECOND,
          SECOND_REPLY,
        ],
        turns: EARLIER_TURNS,
        channels: ["channel-1"],
        links: ["link-1"],
      },
    ]),
  ),
);

const LOST_ANSWER = {
  id: "lost answer",
  from: "gamma",
  to: ["alpha"],
  message: answer("nothing"),
  delivery: done("alpha-2"),
};

const CYCLES: Readonly<Record<string, Case>> = {
  "answers in a circle": {
    mail: [
      { ...ASKED, key: "agent:alpha:alpha-2:0" },
      { ...REPLY, delivery: done("alpha-3") },
      { ...SECOND, key: "agent:alpha:alpha-3:0" },
      { ...SECOND_REPLY, delivery: done("alpha-2") },
    ],
    turns: EARLIER_TURNS,
  },
  "turns in a circle": {
    mail: [
      { ...ASKED, delivery: running("beta-1") },
      { id: "back", from: "beta", to: ["alpha"], key: "agent:beta:beta-1:0", delivery: running("alpha-1") },
    ],
    turns: EARLIER_TURNS,
  },
  "request without turn": {
    mail: [
      { ...ASKED, key: "two:parts" },
      { ...REPLY, delivery: done("alpha-2") },
    ],
    turns: EARLIER_TURNS,
  },
  "request in a channel": {
    mail: [
      { ...ASKED, message: { channelId: "channel-1" }, delivery: running("beta-1") },
      { ...REPLY, message: { ...answer("req"), channelId: "channel-1" }, delivery: running("alpha-1") },
      { ...REPLY, id: "plain reply", delivery: running("alpha-1") },
    ],
    turns: EARLIER_TURNS,
    channels: ["channel-1"],
  },
  "answer turn that also has other work": {
    mail: [
      { ...USER_MAIL, delivery: done("alpha-1") },
      ASKED,
      { id: "note", from: "gamma", to: ["alpha"], message: { expectsReply: false }, delivery: done("alpha-2") },
      { ...REPLY, delivery: done("alpha-2") },
      SECOND,
      SECOND_REPLY,
    ],
    turns: EARLIER_TURNS,
  },
  "answer turn that also has a lost answer": {
    mail: [
      { ...USER_MAIL, delivery: done("alpha-1") },
      ASKED,
      LOST_ANSWER,
      { ...REPLY, delivery: done("alpha-2") },
      SECOND,
      SECOND_REPLY,
    ],
    turns: EARLIER_TURNS,
  },
};

const ROUTINE = {
  id: "routine",
  from: routine("run-1"),
  to: ["alpha"],
  delivery: { ...done("alpha-1"), ...before("alpha-0") },
};
const UPDATE = { id: "update", from: "beta", to: ["alpha"], message: { expectsReply: false } };
const RUNS: Readonly<Record<string, Case>> = Object.fromEntries(
  Object.entries<readonly Mail[]>({
    "no answer": [],
    "update of an earlier turn": [{ ...UPDATE, key: "agent:beta:beta-0:0", delivery: done("alpha-2") }],
    "update of the last turn": [{ ...UPDATE, key: "agent:beta:beta-1:0", delivery: done("alpha-2") }],
    "answer that is also an update": [{ ...REPLY, delivery: done("alpha-2") }],
    "update to another agent": [{ ...UPDATE, to: ["gamma"], key: "agent:beta:beta-1:0" }],
    "update to two agents": [
      { ...UPDATE, to: ["gamma", "alpha"], key: "agent:beta:beta-1:0", delivery: done("alpha-2") },
    ],
    "answer in the same turn": [{ ...REPLY, delivery: done("alpha-1") }],
    "answer without turn": [{ ...REPLY, delivery: done(null) }],
    "steered answer": [{ ...REPLY, delivery: { ...done("alpha-2"), steeredAt: AT } }],
    "failed answer": [{ ...REPLY, delivery: { status: "failed", turnId: "alpha-2" } }],
    "open answer": [REPLY],
    "answer of another agent": [{ ...REPLY, from: "gamma", delivery: done("alpha-2") }],
    "answer of the user": [{ ...REPLY, from: "user", delivery: done("alpha-2") }],
    "answer after a usage limit": [
      { ...REPLY, delivery: { ...done("alpha-3"), ...before("alpha-2") } },
      { ...SECOND, key: "agent:alpha:alpha-2:0" },
    ],
    "request to itself": [{ id: "own", from: "alpha", to: ["alpha"], key: "agent:alpha:alpha-1:1" }],
  }).map(([label, more]) => [
    `routine with ${label}`,
    {
      mail: [
        ROUTINE,
        { ...ASKED, key: "agent:alpha:alpha-0:0", delivery: { ...done("beta-1"), ...before("beta-0") } },
        ...more,
      ],
      turns: EARLIER_TURNS,
    },
  ]),
);

const FAILED = { status: "failed", turnId: "beta-1", error: "No é" };
const failing = (mail: Partial<Mail>, more: readonly Mail[] = []): Case => ({
  mail: [{ id: "req", from: "alpha", to: ["beta"], delivery: FAILED, ...mail }, ...more],
  turns: ["beta-1"],
  tasks: ["task-1"],
});
const FAILURES: Readonly<Record<string, Case>> = {
  "failed request": failing({}),
  "failed request without reason": failing({ delivery: { ...FAILED, error: null } }),
  "failed request with long reason": failing({ delivery: { ...FAILED, error: `${"x".repeat(1_999)}🚀 end` } }),
  "failed request of a task": failing({ message: { senderTaskId: "task-1" } }),
  "failed request of the user": failing({ from: "user" }),
  "failed request to itself": failing({ from: "beta" }),
  "failed request of nobody": failing({ from: agent("") }),
  "failed request in a channel": failing({ message: { channelId: "channel-1" } }),
  "failed note": failing({ message: { expectsReply: false } }),
  "failed request with an answer": failing({}, [REPLY]),
  "failed request in a circle": failing({ message: { replyToMessageId: "other" } }, [
    { id: "other", from: "beta", to: ["alpha"], message: { replyToMessageId: "req" } },
  ]),
  "failed request to its own id": failing({ message: { replyToMessageId: "req" } }),
  "failed request in a chain": failing({ message: { replyToMessageId: "other" } }, [
    { id: "other", from: "gamma", to: ["alpha"] },
  ]),
  "failed request that began at the teammate": failing({ message: { replyToMessageId: "other" } }, [
    { id: "other", from: "beta", to: ["alpha"] },
  ]),
  "failed request that began at the user": failing({ message: { replyToMessageId: "other" } }, [
    { id: "other", from: "user", to: ["alpha"] },
  ]),
  "failed request that began at nobody": failing({ message: { replyToMessageId: "other" } }, [
    { id: "other", from: agent(""), to: ["alpha"] },
  ]),
  "failed request after a lost message": failing({ message: { replyToMessageId: "nothing" } }),
  "interrupted request": failing({ delivery: { status: "interrupted", turnId: "beta-1" } }),
  "interrupted steered request": failing({ delivery: { status: "interrupted", turnId: "beta-1", steeredAt: AT } }),
  "interrupted request with own turn": failing({
    delivery: { status: "interrupted", turnId: "req>beta", steeredAt: AT },
  }),
  "completed request": failing({ delivery: done("beta-1") }),
};

const OWN = { from: "alpha", to: ["alpha"], message: { senderTaskId: "task-1", expectsReply: false } };
const report = (id: string, message: Fields = {}, delivery: Fields = {}): Mail => ({
  ...OWN,
  id,
  message: { ...OWN.message, ...message },
  delivery,
});
const QUEUES: Readonly<Record<string, Case>> = {
  ...Object.fromEntries(
    Object.entries<Mail>({
      "another plain one": report("other"),
      "another turn": report("other", {}, before("alpha-9")),
      channel: report("other", { channelId: "channel-1" }),
      messaging: report("other", { messaging: LINK }),
      "messaging return": report("other", { messagingReturn: LINK }),
      "held requests": report("other", { heldRequestIds: ["req"] }),
      "no held requests": report("other", { heldRequestIds: [], requesterIds: [] }),
      requesters: report("other", { requesterIds: ["beta"] }),
      "a reply": report("other", { replyToMessageId: "first" }),
      "a question": { ...report("other"), message: { senderTaskId: "task-1" } },
      "a lane": report("other", { taskId: "task-1" }),
      "a plan": report("other", {}, plan(["alpha-1"])),
      "a waiting plan": report("other", {}, plan(["alpha-1"], true)),
      "no task": { ...report("other"), message: { expectsReply: false } },
      "a teammate": { ...report("other"), from: "beta" },
    }).map(([label, other]) => [
      `own reports with ${label}`,
      { mail: [report("first"), report("second"), other, report("last")], tasks: ["task-1"], links: ["link-1"] },
    ]),
  ),
  "own reports with a repeated result": {
    mail: [report("first"), report("second"), report("last")],
    keys: { "restarted-result:second>alpha": "second" },
  },
  "own reports after a usage limit": {
    mail: [report("first", {}, before("alpha-1")), report("second", {}, before("alpha-1")), report("last")],
  },
  "work of a task": {
    mail: [
      { id: "one", from: "beta", to: ["alpha"], message: { taskId: "task-1", requesterIds: ["beta", "gamma"] } },
      { id: "two", from: "beta", to: ["alpha"], message: { taskId: "task-1", requesterIds: ["beta"] } },
      { id: "queued turn", from: "beta", to: ["alpha"], delivery: { turnId: "alpha-1" } },
      { id: "running turn", from: "beta", to: ["alpha"], delivery: running("alpha-1") },
      { id: "circle one", from: "beta", to: ["alpha"], message: { replyToMessageId: "circle two" } },
      { id: "circle two", from: "alpha", to: ["beta"], message: { replyToMessageId: "circle one" } },
    ],
    turns: ["alpha-1"],
    tasks: ["task-1"],
  },
  "messages of people": {
    mail: [
      { id: "first", from: "user", to: ["alpha"] },
      { id: "second", from: "user", to: ["alpha"] },
      { id: "third", from: "user", to: ["alpha"], message: { messagingReturn: LINK } },
      { id: "fourth", from: "user", to: ["alpha"] },
    ],
  },
  "waiting plans": {
    mail: [
      { id: "main one", from: "user", to: ["alpha"], delivery: plan(["alpha-1"], true) },
      { id: "task one", from: "user", to: ["alpha"], message: { taskId: "task-1" }, delivery: plan(["alpha-2"], true) },
      { id: "main two", from: "user", to: ["alpha"], delivery: plan(["alpha-1", "alpha-3"], true) },
      { id: "task two", from: "user", to: ["alpha"], message: { taskId: "task-1" }, delivery: plan(["alpha-4"], true) },
      { id: "other agent", from: "user", to: ["beta"], delivery: plan(["beta-1"], true) },
      { id: "plain", from: "user", to: ["alpha"] },
      { id: "sent", from: "alpha", to: ["beta", "gamma"], delivery: plan(["beta-1"], true) },
      {
        id: "sent note",
        from: "alpha",
        to: ["beta"],
        message: { expectsReply: false },
        delivery: plan(["beta-1"], true),
      },
    ],
    turns: ["alpha-1", "beta-1"],
    tasks: ["task-1"],
  },
  "welcome work": {
    mail: [
      { id: "welcome", from: "user", to: ["alpha"], message: { welcome: true }, delivery: running("alpha-1") },
      { id: "work", from: "user", to: ["alpha"], message: { taskId: "task-1" }, delivery: running("alpha-2") },
      { id: "failed welcome", from: "user", to: ["beta"], message: { welcome: true }, delivery: FAILED },
      { id: "failed", from: "user", to: ["beta"], delivery: FAILED },
      { id: "failed again", from: "user", to: ["beta"], delivery: { ...FAILED, error: "Second" } },
      { id: "failed of gamma", from: "user", to: ["gamma"], delivery: { status: "failed", turnId: "gamma-1" } },
    ],
    turns: ["alpha-1", "beta-1", "gamma-1"],
    tasks: ["task-1"],
  },
  "sent and lost": {
    mail: [
      { id: "to nobody", from: "alpha", to: [] },
      { id: "answer to nobody", from: "beta", to: [], message: answer("to nobody") },
      { id: "copy", from: "user", to: [], message: { channelId: "channel-1" } },
      { id: "to self", from: "alpha", to: ["alpha"] },
    ],
    channels: ["channel-1"],
  },
};

export const turns: Part = async (context) => {
  for (const cases of [HELD, HOLDING, ANSWERS, EARLIER, CYCLES, RUNS, QUEUES])
    for (const [name, value] of Object.entries(cases)) {
      const s = open(context, name, value);
      await s.open("none");
      if (value.provider)
        s.mailbox.useTaskRunsInProvider((agentId, taskId) => agentId === "beta" && taskId === "task-b");
      await s.look("state");
      s.close();
    }
  await failures(context);
  await returns(context);
  await runIds(context);
  await runtimeWork(context);
  await repeats(context);
  await whileSaved(context);
  await oldKeys(context);
  await taskAnswers(context);
};

function open(context: Parameters<Part>[0], name: string, value: Case): Session {
  const s = new Session(context, `turns ${name}`, true);
  s.agents.push("gamma");
  const deliveries = value.mail.flatMap(({ id, to, delivery, each }, index) =>
    to.map((recipient) =>
      deliveryRow(`${id}>${recipient}`, id, {
        recipientAgentId: recipient,
        queueOrder: index,
        createdAt: at(index),
        ...delivery,
        ...each?.[recipient],
      }),
    ),
  );
  const keyed = value.mail.flatMap(({ id, key }) => (key ? [[key, id] as const] : []));
  writeLegacy(
    s,
    legacyState({
      messages: value.mail.map(({ id, from, message }, index) =>
        messageRow(id, { sender: senderOf(from), createdAt: at(index), ...message }),
      ),
      deliveries,
      idempotency: { ...Object.fromEntries(keyed), ...value.keys },
    }),
  );
  for (const { id, to } of value.mail) {
    s.messages.set(id, id);
    for (const recipient of to) s.deliveries.set(`${id}>${recipient}`, `${id}>${recipient}`);
  }
  for (const turn of value.turns ?? []) s.turns.add(turn);
  for (const task of value.tasks ?? []) s.tasks.add(task);
  for (const channel of value.channels ?? []) s.channels.add(channel);
  for (const link of value.links ?? []) s.links.add(link);
  return s;
}

const senderOf = (from: string | Fields) => (typeof from !== "string" ? from : from === "user" ? USER : agent(from));

async function failures(context: Parameters<Part>[0]): Promise<void> {
  for (const [name, value] of Object.entries(FAILURES)) {
    const s = open(context, name, value);
    await s.open("none");
    for (const [label, recovered, temporary, openTask, known] of [
      ["unknown agent", false, false, true, false],
      ["first", false, false, false, true],
      ["recovered", true, true, true, true],
    ] as const)
      await s.effect(label, (mailbox) =>
        mailbox.answerFailedRequest(
          "req>beta",
          () => openTask,
          () => known,
          recovered,
          temporary,
        ),
      );
    s.close();
  }
}

async function returns(context: Parameters<Part>[0]): Promise<void> {
  const back = (id: string, messagingReturn?: Fields, from = "beta"): Mail => ({
    id,
    from,
    to: ["alpha", "gamma"],
    ...(messagingReturn ? { message: { messagingReturn, senderTaskId: "task-1" } } : {}),
  });
  const s = open(context, "messaging returns", {
    mail: [
      back("one", LINK),
      back("same", LINK),
      back("other link", { ...LINK, linkId: "link-2" }),
      back("other message", { ...LINK, platformMessageId: "p-2" }),
      back("none"),
      back("of gamma", LINK, "gamma"),
      back("of user", LINK, "user"),
    ],
  });
  await s.open("none");
  for (const other of ["one", "same", "other link", "other message", "none", "of gamma", "of user", "unknown"])
    await s.ask(other, () => [
      s.mailbox.answerReturn(["one", other], ["beta"]) ?? null,
      s.mailbox.answerReturn([other, "one"], ["beta"]) ?? null,
      s.mailbox.answerReturn(["one", other], ["beta", "gamma"]) ?? null,
      s.mailbox.answerReturn([other], []) ?? null,
      s.mailbox.answerTaskId("alpha", other, ["beta", "gamma"]),
      s.mailbox.answerTaskId("alpha", other, ["beta", "beta"]),
      s.mailbox.answerTaskId("beta", other, ["beta"]),
    ]);
  await s.ask("no requests", () => s.mailbox.answerReturn([], ["beta"]) ?? null);
  s.close();
}

async function runIds(context: Parameters<Part>[0]): Promise<void> {
  const ids = ["00000000-0000-4000-8000-0000000000a0", "a0000000", "short", "00000000-0000-4000-8000-00000000zz00"];
  const s = open(context, "run ids", { mail: ids.map((id) => ({ id: `m ${id}`, from: "user", to: ["alpha"] })) });
  writeLegacy(
    s,
    legacyState({
      messages: ids.map((id) => messageRow(`m ${id}`)),
      deliveries: ids.map((id, index) => deliveryRow(id, `m ${id}`, { queueOrder: index })),
    }),
  );
  await s.open("none");
  for (const id of [
    "00000000-0000-4000-8000-0000000000a1",
    "00000000-0000-4000-8000-0000000000b0",
    "00000000-0000-4000-8000-0000000000b1",
    "00000000-0000-4000-8000-0000000000a0",
    "a0000001",
    "A0000001",
    "a0000010",
    "a0000011",
    "a000000",
    "short",
    "",
  ])
    await s.ask(id, () => [
      s.mailbox.deliveryForProviderMessage("alpha", id)?.delivery.id ?? null,
      s.mailbox.deliveryForProviderMessage("beta", id)?.delivery.id ?? null,
    ]);
  s.close();
}

async function runtimeWork(context: Parameters<Part>[0]): Promise<void> {
  const value = QUEUES["welcome work"];
  if (!value) return;
  const s = open(context, "runtime work", value);
  await s.open("none");
  const failed = new Map([
    ["beta", "beta-1"],
    ["gamma", "gamma-1"],
  ]);
  for (const agents of [["alpha", "alpha", "beta"], ["beta"], ["gamma", "nobody"], []])
    await s.ask(agents.join(" "), () => ({
      failed: s.mailbox.listRuntimeWork(agents, failed),
      none: s.mailbox.listRuntimeWork(agents, new Map()),
    }));
  s.close();
}

async function repeats(context: Parameters<Part>[0]): Promise<void> {
  const variants: Readonly<Record<string, Partial<Mail>>> = {
    user: { from: "user" },
    routine: { from: routine("run-1") },
    question: { from: "beta" },
    note: { from: "beta", message: { expectsReply: false } },
    answer: { from: "beta", message: answer("req") },
    "question as reply": { from: "beta", message: { replyToMessageId: "req" } },
    "channel answer": { from: "beta", message: { ...answer("req"), channelId: "channel-1" } },
    "channel routine": { from: routine("run-1"), message: { channelId: "channel-1" } },
  };
  for (const [name, mail] of Object.entries(variants))
    for (const [label, delivery] of Object.entries({
      running: running("alpha-1"),
      starting: { status: "starting", turnId: null },
      steered: { ...running("alpha-1"), steeredAt: AT },
      "own turn": { ...running("work>alpha"), steeredAt: AT },
      "without turn": { ...done(null), steeredAt: AT },
      "queued and steered": { turnId: "alpha-1", steeredAt: AT },
      cancelled: { status: "cancelled", turnId: "alpha-1", steeredAt: AT },
      failed: { status: "failed", turnId: "alpha-1", steeredAt: AT },
    })) {
      if (name !== "user" && name !== "answer" && label !== "running") continue;
      const s = open(context, `restart ${name} ${label}`, {
        mail: [{ id: "work", from: "user", to: ["alpha"], delivery, ...mail }],
        turns: ["alpha-1"],
      });
      await s.open("none");
      await s.rows("before");
      await s.effect("move for another agent", (mailbox) => mailbox.moveSteerToTurn("beta", "work>alpha"));
      await s.effect("move", (mailbox) => mailbox.moveSteerToTurn("alpha", "work>alpha"));
      await s.effect("move unknown", (mailbox) => mailbox.moveSteerToTurn("alpha", "nothing"));
      for (const retry of [true, false, true, false])
        await s.effect(`restart ${retry}`, (mailbox) => mailbox.requeueAfterRestart("work>alpha", retry));
      await s.effect("start", (mailbox) => mailbox.markStarting("work>alpha"));
      await s.effect("run", (mailbox) => mailbox.markRunning("work>alpha", "alpha-2"));
      await s.effect("restart again", (mailbox) => mailbox.requeueAfterRestart("work>alpha", name.includes("routine")));
      await s.effect("restore", (mailbox) => mailbox.restoreUnsteered("work>alpha", "work>alpha"));
      s.close();
    }
}

async function whileSaved(context: Parameters<Part>[0]): Promise<void> {
  const s = open(context, "while saved", {
    mail: [
      report("first"),
      report("second"),
      { id: "third", from: "user", to: ["alpha"] },
      { id: "fourth", from: "user", to: ["alpha"] },
      { id: "fifth", from: "user", to: ["alpha"] },
    ],
  });
  await s.open("none");
  for (const saved of ["first", "second", "third", "fourth"]) {
    const draft = await s.draft(`${saved}.txt`);
    await s.act(`save ${saved}`, async () => {
      const saving = s.run(s.mailbox.updateQueuedMessage("alpha", `${saved}>alpha`, "New", [], [draft]));
      const ids = (contexts: readonly { readonly delivery: { readonly id: string } }[]) =>
        contexts.map(({ delivery }) => delivery.id);
      const answers = {
        next: s.mailbox.nextQueued("alpha")?.delivery.id ?? null,
        reports: ids(s.mailbox.ownTaskReportsToStartWith("first>alpha")),
        user: ids(s.mailbox.userMessagesToStartWith("third>alpha")),
        replies: ids(s.mailbox.repliesToStartWith("third>alpha")),
        joins: s.mailbox.joinsRunningTurn(`${saved}>alpha`),
      };
      await saving;
      return answers;
    });
  }
  s.close();
}

async function taskAnswers(context: Parameters<Part>[0]): Promise<void> {
  const inTask = (id: string, from: string, message: Fields = {}, to: readonly string[] = ["alpha"]): Mail => ({
    id,
    from,
    to,
    message: { taskId: "task-1", ...message },
  });
  const s = open(context, "task answers", {
    mail: [
      inTask("own", "alpha"),
      inTask("own reply", "alpha", { replyToMessageId: "own" }),
      inTask("teammate", "beta"),
      inTask("teammate reply", "beta", answer("own")),
      inTask("twice", "beta", answer("own"), ["alpha", "beta"]),
      inTask("user", "user"),
      inTask("other task", "beta", { taskId: "task-2" }),
    ],
    tasks: ["task-1", "task-2"],
  });
  await s.open("full");
  await s.effect("return", (mailbox) => mailbox.returnTaskAnswers("alpha", "task-1"), "full");
  await s.effect("return again", (mailbox) => mailbox.returnTaskAnswers("alpha", "task-1"));
  s.close();
}

async function oldKeys(context: Parameters<Part>[0]): Promise<void> {
  const s = open(context, "old keys", {
    mail: [
      { id: "old", from: "user", to: ["alpha"] },
      { id: "new", from: "user", to: ["alpha"] },
    ],
    keys: { "x:old": "old", "x:new": "new", "x:gone": "gone", "y:gone": "gone" },
  });
  for (const key of ["x:old", "x:new", "x:gone", "y:gone"]) s.keys.add(key);
  await s.open("full");
  await s.act("forget before both", () => s.mailbox.forgetIdempotencyKeys("x:", new Date(at(0))), "full");
  await s.act("forget the old", () => s.mailbox.forgetIdempotencyKeys("x:", new Date(at(1))), "full");
  await s.act("forget nothing", () => s.mailbox.forgetIdempotencyKeys("none", new Date(at(9))));
  await s.send("next");
  s.close();
}
