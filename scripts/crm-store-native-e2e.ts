import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { CrmChange, CrmProposedChange } from "@openbot/contracts/ipc";
import { sourceText } from "@openbot/i18n/source";
import { Effect } from "effect";
import { CrmError } from "../src/backend/crm/crm-handle";
import {
  CRM_CUSTOMER_COLUMNS,
  CRM_PAYMENT_SELECT,
  CrmStore,
  CrmWrite,
  decodeCrmNumberCursor,
  encodeCrmCursor,
  localCrmDate,
  normalizeCrmSearch,
} from "../src/backend/crm/crm-store";
import { crmEncodeCursorJsonNative, operations } from "../src/backend/crm/crm-store-native";
import { OpenBotDatabase } from "../src/backend/openbot-database";

const OUT = resolve(import.meta.dirname, "../.openbot-build/crm-store-native-e2e");
mkdirSync(OUT, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function check(name: string, run: () => void): void {
  try {
    run();
    results.push({ name, pass: true });
  } catch (error) {
    results.push({ name, pass: false });
    process.stderr.write(`${name}: ${error instanceof Error ? (error.stack ?? error.message) : String(error)}\n`);
  }
}

type TestCrmKey =
  | "error.crm.badCursor"
  | "error.crm.builtinStatus"
  | "error.crm.currencyInUse"
  | "error.crm.customerMissing"
  | "error.crm.paymentMissing"
  | "error.crm.paymentPaid"
  | "error.crm.planEndsBeforeStart"
  | "error.crm.planMissing"
  | "error.crm.proposalMissing"
  | "error.crm.sourceOwned"
  | "error.crm.splitTotal"
  | "error.crm.statusExists"
  | "error.crm.tagExists"
  | "error.crm.tagMissing"
  | "error.crm.tooManyProposals";

function refused(run: () => unknown, key: TestCrmKey): void {
  let caught: unknown;
  try {
    run();
  } catch (error) {
    caught = error;
  }
  assert.ok(caught instanceof CrmError, `Expected ${key} refusal, got ${String(caught)}`);
  assert.equal(caught.code, "refused");
  assert.equal(caught.message, sourceText(key));
}

function missing(run: () => unknown, key: TestCrmKey): void {
  let caught: unknown;
  try {
    run();
  } catch (error) {
    caught = error;
  }
  assert.ok(caught instanceof CrmError, `Expected ${key} missing, got ${String(caught)}`);
  assert.equal(caught.code, "missing");
  assert.equal(caught.message, sourceText(key));
}

const root = await mkdtemp(join(tmpdir(), "openbot-crm-store-native-"));
const database = new OpenBotDatabase(root);
await Effect.runPromise(database.initialize());
const db = database.connection;
let clock = new Date("2026-03-15T12:00:00.000Z");
const store = new CrmStore({ database, now: () => new Date(clock) });
const person = { kind: "person" as const, id: "user-1", name: "Ada" };
const apply = (change: CrmChange) => store.apply(change, person);
const applyId = (change: CrmChange): string => {
  const result = apply(change);
  assert.equal(result.ok, true);
  if (!result.ok || typeof result.id !== "string") throw new Error("Expected a new id.");
  return result.id;
};

try {
  check("exports:sql", () => {
    assert.ok(CRM_CUSTOMER_COLUMNS.startsWith("c.*,"));
    assert.ok(CRM_CUSTOMER_COLUMNS.includes("AS late_minor"));
    assert.ok(CRM_PAYMENT_SELECT.includes("JOIN crm_customers AS c"));
    assert.equal(
      localCrmDate(clock),
      `${clock.getFullYear()}-${String(clock.getMonth() + 1).padStart(2, "0")}-${String(clock.getDate()).padStart(2, "0")}`,
    );
  });

  check("exports:old-operations", () => {
    assert.deepEqual(operations.customerTextNative({ name: "Acme", contact_name: "Ada" }), {
      name: "Acme",
      contactName: "Ada",
      contactEmail: null,
      phone: null,
      billingEmail: null,
      domain: null,
      taxId: null,
      address: null,
      stripeCustomerId: null,
      notes: null,
    });
    assert.equal(operations.knownErrorKeyNative("error.crm.sourceOwned"), true);
    assert.equal(operations.knownErrorKeyNative("error.crm.nope"), false);
    assert.equal(
      operations.sourceOwnsNative({
        kind: "payment-split",
        planSourcePresent: false,
        paymentSourcePresent: true,
        anyPaymentSourcePresent: false,
        linkedChange: false,
      }),
      true,
    );
    assert.equal(crmEncodeCursorJsonNative(["2026-03-15", 42]), '["2026-03-15",42]');
    assert.deepEqual(decodeCrmNumberCursor(encodeCrmCursor(["2026-03-15", 42])), ["2026-03-15", 42]);
    refused(() => decodeCrmNumberCursor(encodeCrmCursor(JSON.parse('["2026-03-15","x"]'))), "error.crm.badCursor");
    refused(() => store.payments({ state: "open", after: "!!!" }), "error.crm.badCursor");
  });

  let customerId = "";

  check("customer-create", () => {
    customerId = applyId({
      kind: "customer-create",
      customer: {
        name: "Café 界",
        currency: "EUR",
        statusId: "customer",
        contactName: "Élodie",
        notes: "Pays tôt",
        method: "transfer",
      },
    });
    const customer = store.customer(customerId);
    assert.equal(customer.name, "Café 界");
    assert.equal(customer.contactName, "Élodie");
    assert.equal(customer.number, 1);
    assert.equal(customer.revision, 1);
    assert.equal(customer.method, "transfer");
    const raw = db
      .prepare("SELECT search_text, revision, created_at FROM crm_customers WHERE customer_id = ?")
      .get(customerId);
    assert.ok(raw);
    const expectedSearch = JSON.stringify(
      Object.fromEntries(
        [
          ["name", "Café 界"],
          ["contactName", "Élodie"],
          ["contactEmail", ""],
          ["phone", ""],
          ["billingEmail", ""],
          ["domain", ""],
          ["taxId", ""],
          ["address", ""],
          ["stripeCustomerId", ""],
          ["notes", "Pays tôt"],
        ].map(([field, value]) => [field, normalizeCrmSearch(String(value))]),
      ),
    );
    assert.equal(raw.search_text, expectedSearch);
    assert.equal(raw.created_at, "2026-03-15T12:00:00.000Z");
    assert.equal(raw.revision, 1);
    const page = store.activity({ customerId });
    assert.equal(page.activity[0]?.kind, "customer-created");
    assert.deepEqual(page.activity[0]?.details, { number: 1 });
    assert.equal(page.activity[0]?.proposedBy, null);
  });

  check("customer-update", () => {
    clock = new Date("2026-03-15T13:00:00.000Z");
    apply({
      kind: "customer-update",
      customerId,
      patch: { phone: "+33 6 000", ownerAgentId: "agent-1", method: null, contactEmail: "élodie@example.com" },
      baseRevision: 1,
    });
    const customer = store.customer(customerId);
    assert.equal(customer.phone, "+33 6 000");
    assert.equal(customer.contactEmail, "élodie@example.com");
    assert.equal(customer.ownerAgentId, "agent-1");
    assert.equal(customer.method, null);
    assert.equal(customer.revision, 2);
    const conflict = apply({
      kind: "customer-update",
      customerId,
      patch: { phone: "+33 6 111" },
      baseRevision: 1,
    });
    assert.deepEqual(conflict, { ok: false, conflict: "revision" });
    missing(
      () => apply({ kind: "customer-update", customerId: "missing", patch: { phone: "x" }, baseRevision: 1 }),
      "error.crm.customerMissing",
    );
    const activity = store.activity({ customerId });
    assert.ok(activity.activity.some((item) => item.kind === "field-changed" && item.details.field === "ownerAgentId"));
    assert.ok(activity.activity.some((item) => item.kind === "field-changed" && item.details.field === "contactEmail"));
  });

  let tagId = "";
  let statusId = "";

  check("tags-and-statuses", () => {
    tagId = applyId({ kind: "tag-create", label: "vip" });
    refused(() => apply({ kind: "tag-create", label: "vip" }), "error.crm.tagExists");
    apply({ kind: "agent-access", agentIds: ["agent-1"] });
    apply({ kind: "private-fields", fields: ["notes", "phone", "amounts"] });
    assert.deepEqual(store.privateFields(), ["phone", "notes", "amounts"]);
    assert.equal(store.hasAgentAccess("agent-1"), true);
    statusId = applyId({ kind: "status-create", label: "Trial" });
    assert.equal(store.status(statusId).tone, "warning-light");
    refused(() => apply({ kind: "status-create", label: "Trial" }), "error.crm.statusExists");
    refused(() => apply({ kind: "status-rename", statusId: "lead", label: "Lead" }), "error.crm.builtinStatus");
    apply({ kind: "status-rename", statusId, label: "Trial Plus" });
    assert.equal(store.status(statusId).label, "Trial Plus");
    apply({ kind: "customer-update", customerId, patch: { statusId }, baseRevision: 2 });
    apply({ kind: "customer-tags", customerId, tagIds: [tagId] });
    let customer = store.customer(customerId);
    assert.equal(customer.statusId, statusId);
    assert.deepEqual(customer.tagIds, [tagId]);
    let activity = store.activity({ customerId });
    const tagsChanged = activity.activity.find((item) => item.kind === "tags-changed");
    assert.deepEqual(tagsChanged?.details, { added: "vip", removed: null });
    const statusChanged = activity.activity.find((item) => item.kind === "status-changed");
    assert.deepEqual(statusChanged?.details, {
      from: "customer",
      to: statusId,
      fromLabel: null,
      toLabel: "Trial Plus",
    });
    apply({ kind: "customer-tags", customerId, tagIds: [] });
    activity = store.activity({ customerId });
    assert.ok(
      activity.activity.some(
        (item) => item.kind === "tags-changed" && item.details.added === null && item.details.removed === "vip",
      ),
    );
    apply({ kind: "customer-tags", customerId, tagIds: [tagId] });
    apply({ kind: "status-delete", statusId, replaceWith: "former" });
    apply({ kind: "tag-delete", tagId });
    customer = store.customer(customerId);
    assert.equal(customer.statusId, "former");
    assert.deepEqual(customer.tagIds, []);
    missing(() => apply({ kind: "tag-delete", tagId }), "error.crm.tagMissing");
    refused(
      () => apply({ kind: "status-delete", statusId: "lead", replaceWith: "customer" }),
      "error.crm.builtinStatus",
    );
  });

  let planId = "";
  let firstPaymentId = "";

  check("plan-and-payments", () => {
    planId = applyId({
      kind: "plan-create",
      plan: { customerId, name: "Abonnement é", amountMinor: 4900, every: "month", startsOn: "2026-01-31" },
    });
    const customer = store.customer(customerId);
    assert.deepEqual(
      customer.plans.map((plan) => [plan.id, plan.name, plan.amountMinor, plan.every, plan.startsOn, plan.source]),
      [[planId, "Abonnement é", 4900, "month", "2026-01-31", null]],
    );
    let open = store.payments({ state: "open", customerId }).payments;
    assert.deepEqual(
      open.map((payment) => [payment.planId, payment.dueOn, payment.label, payment.amountMinor, payment.method]),
      [[planId, "2026-01-31", "Abonnement é", 4900, null]],
    );
    firstPaymentId = open[0]?.id ?? "";
    refused(
      () =>
        apply({
          kind: "customer-update",
          customerId,
          patch: { currency: "USD" },
          baseRevision: store.customerRecord(customerId).revision,
        }),
      "error.crm.currencyInUse",
    );
    apply({ kind: "plan-update", planId, patch: { name: "Pro é", amountMinor: 5200, every: "quarter" } });
    assert.equal(store.plan(planId).name, "Pro é");
    assert.equal(store.plan(planId).amountMinor, 5200);
    assert.equal(store.plan(planId).every, "quarter");
    open = store.payments({ state: "open", customerId }).payments;
    assert.equal(open[0]?.amountMinor, 5200);
    assert.equal(open[0]?.label, "Abonnement é");
    apply({ kind: "plan-update", planId, patch: { every: "month" } });
    refused(() => apply({ kind: "plan-end", planId, endsOn: "2026-01-30" }), "error.crm.planEndsBeforeStart");
    apply({ kind: "payment-paid", paymentIds: [firstPaymentId], paidAt: "2026-02-02T10:00:00.000Z" });
    const paid = store.payments({ state: "paid", customerId }).payments;
    assert.deepEqual(
      paid.map((payment) => [payment.id, payment.paidAt]),
      [[firstPaymentId, "2026-02-02T10:00:00.000Z"]],
    );
    open = store.payments({ state: "open", customerId }).payments;
    assert.deepEqual(
      open.map((payment) => [payment.dueOn, payment.planId]),
      [["2026-02-28", planId]],
    );
    const nextId = open[0]?.id ?? "";
    apply({ kind: "payment-paid", paymentIds: [nextId], paidAt: null });
    assert.equal(store.payments({ state: "open", customerId }).payments[0]?.dueOn, "2026-02-28");
    apply({
      kind: "payment-update",
      paymentId: nextId,
      patch: { label: "Fév", amountMinor: 5300, dueOn: "2026-03-01", method: "cash" },
    });
    const updated = store.payments({ state: "open", customerId }).payments[0];
    assert.equal(updated?.label, "Fév");
    assert.equal(updated?.amountMinor, 5300);
    assert.equal(updated?.dueOn, "2026-03-01");
    assert.equal(updated?.method, "cash");
    apply({
      kind: "payment-split",
      paymentId: nextId,
      parts: [
        { amountMinor: 2000, dueOn: "2026-03-01" },
        { amountMinor: 3300, dueOn: "2026-03-15" },
      ],
    });
    open = store.payments({ state: "open", customerId }).payments;
    assert.equal(open.length, 2);
    assert.deepEqual(
      open.map((payment) => [payment.amountMinor, payment.dueOn]),
      [
        [2000, "2026-03-01"],
        [3300, "2026-03-15"],
      ],
    );
    const splitActivity = store.activity({ customerId }).activity.find((item) => item.kind === "payment-split");
    assert.equal(splitActivity?.details.parts, 2);
    assert.equal(splitActivity?.details.numbers, "2, 3");
    refused(
      () =>
        apply({
          kind: "payment-split",
          paymentId: nextId,
          parts: [
            { amountMinor: 1, dueOn: "2026-03-01" },
            { amountMinor: 1, dueOn: "2026-03-02" },
          ],
        }),
      "error.crm.splitTotal",
    );
    refused(
      () =>
        apply({
          kind: "payment-split",
          paymentId: firstPaymentId,
          parts: [
            { amountMinor: 2600, dueOn: "2026-03-01" },
            { amountMinor: 2600, dueOn: "2026-03-02" },
          ],
        }),
      "error.crm.paymentPaid",
    );
    apply({ kind: "payment-paid", paymentIds: [open[0]?.id ?? ""], paidAt: "2026-03-05T08:00:00.000Z" });
    const deletedId = open[1]?.id ?? "";
    apply({ kind: "payment-delete", paymentId: deletedId });
    missing(() => store.payment(deletedId), "error.crm.paymentMissing");
    assert.equal(store.customer(customerId).paidMinor, 5200 + 2000);
    apply({ kind: "plan-delete", planId });
    missing(() => store.plan(planId), "error.crm.planMissing");
    const remaining = store.payments({ state: "paid", customerId }).payments;
    assert.ok(remaining.every((payment) => payment.planId === null));
  });

  check("plan-end", () => {
    const endCustomer = applyId({ kind: "customer-create", customer: { name: "End", currency: "USD" } });
    const endPlan = applyId({
      kind: "plan-create",
      plan: { customerId: endCustomer, name: "End", amountMinor: 100, every: "month", startsOn: "2026-04-01" },
    });
    const first = store.payments({ state: "open", customerId: endCustomer }).payments[0];
    assert.ok(first);
    apply({ kind: "payment-paid", paymentIds: [first.id], paidAt: "2026-04-02T00:00:00.000Z" });
    assert.equal(store.payments({ state: "open", customerId: endCustomer }).payments[0]?.dueOn, "2026-05-01");
    apply({ kind: "plan-end", planId: endPlan, endsOn: "2026-04-15" });
    assert.equal(store.payments({ state: "open", customerId: endCustomer }).payments.length, 0);
    const ended = store.activity({ customerId: endCustomer }).activity.find((item) => item.kind === "plan-ended");
    assert.equal(ended?.details.removedPayments, 1);
    assert.equal(ended?.details.endsOn, "2026-04-15");
  });

  check("single-use-plan", () => {
    const singleCustomer = applyId({ kind: "customer-create", customer: { name: "One", currency: "USD" } });
    applyId({
      kind: "plan-create",
      plan: { customerId: singleCustomer, name: "Once", amountMinor: 100, every: "once", startsOn: "2026-04-01" },
    });
    const payment = store.payments({ state: "open", customerId: singleCustomer }).payments[0];
    assert.ok(payment);
    apply({ kind: "payment-paid", paymentIds: [payment.id], paidAt: "2026-04-02T00:00:00.000Z" });
    assert.equal(store.payments({ state: "open", customerId: singleCustomer }).payments.length, 0);
  });

  check("source-and-proposals", () => {
    db.prepare(
      "INSERT INTO crm_sources (source_id, kind, test_mode, account_label, key_hint, state, connected_at) VALUES (?, 'stripe', 0, 'Main', '1234', 'ok', ?)",
    ).run("a".repeat(32), "2026-03-15T12:00:00.000Z");
    const sourceCustomer = applyId({
      kind: "customer-create",
      customer: { name: "Source", currency: "USD", stripeCustomerId: "cus_1" },
    });
    db.prepare("UPDATE crm_customers SET source_id = ?, source_ref = ? WHERE customer_id = ?").run(
      "a".repeat(32),
      "stripe:cus_1",
      sourceCustomer,
    );
    apply({ kind: "customer-update", customerId: sourceCustomer, patch: { phone: "1" }, baseRevision: 1 });
    refused(
      () =>
        apply({
          kind: "customer-update",
          customerId: sourceCustomer,
          patch: { stripeCustomerId: "cus_2" },
          baseRevision: 2,
        }),
      "error.crm.sourceOwned",
    );
    assert.equal(
      store.sourceOwns({ kind: "customer-update", customerId: sourceCustomer, patch: { stripeCustomerId: "cus_2" } }),
      true,
    );
    assert.equal(store.sourceOwns({ kind: "customer-update", customerId, patch: { phone: "2" } }), false);
    const sourcePlan = "b".repeat(32);
    db.prepare(
      `INSERT INTO crm_plans (plan_id, customer_id, name, amount_minor, every, starts_on, source_id, source_ref, created_at, updated_at)
       VALUES (?, ?, 'Imported', 100, 'month', '2026-04-01', ?, 'stripe:sub_1', ?, ?)`,
    ).run(sourcePlan, sourceCustomer, "a".repeat(32), "2026-03-15T12:00:00.000Z", "2026-03-15T12:00:00.000Z");
    assert.equal(store.sourceOwns({ kind: "plan-update", planId: sourcePlan, patch: { name: "X" } }), true);
    refused(() => apply({ kind: "plan-update", planId: sourcePlan, patch: { name: "X" } }), "error.crm.sourceOwned");
    refused(() => apply({ kind: "plan-delete", planId: sourcePlan }), "error.crm.sourceOwned");
    const proposalChange: CrmProposedChange = {
      kind: "customer-update",
      customerId,
      patch: { domain: "acme.example" },
    };
    const proposalId = store.propose({
      agentId: "agent-1",
      customerId,
      threadId: "thread-1",
      reason: "Site moved",
      change: proposalChange,
    });
    apply({ kind: "proposal-decide", proposalId, approve: true });
    assert.equal(store.customerRecord(customerId).domain, "acme.example");
    const proposalActivity = store.activity({ customerId }).activity.find((item) => item.proposedBy === "agent-1");
    assert.equal(proposalActivity?.kind, "field-changed");
    const rejectChange: CrmProposedChange = {
      kind: "customer-update",
      customerId,
      patch: { domain: "wrong.example" },
    };
    const rejectId = store.propose({
      agentId: "agent-1",
      customerId,
      threadId: null,
      reason: "Wrong",
      change: rejectChange,
    });
    apply({ kind: "proposal-decide", proposalId: rejectId, approve: false });
    assert.ok(store.activity({ customerId }).activity.some((item) => item.kind === "proposal-rejected"));
    missing(() => apply({ kind: "proposal-decide", proposalId: rejectId, approve: true }), "error.crm.proposalMissing");
    const badId = "c".repeat(32);
    db.prepare(
      "INSERT INTO crm_proposals (proposal_id, agent_id, customer_id, reason, change_json, created_at) VALUES (?, 'agent-1', NULL, 'Bad', ?, ?)",
    ).run(badId, JSON.stringify({ kind: "nope" }), "2026-03-15T12:00:00.000Z");
    apply({ kind: "proposal-decide", proposalId: badId, approve: false });
  });

  check("proposal-limit", () => {
    const limitCustomer = applyId({ kind: "customer-create", customer: { name: "Limit", currency: "USD" } });
    const change: CrmProposedChange = { kind: "customer-update", customerId: limitCustomer, patch: { phone: "1" } };
    for (let index = 0; index < 50; index += 1) {
      store.propose({ agentId: "agent-limit", customerId: limitCustomer, threadId: null, reason: "r", change });
    }
    refused(
      () => store.propose({ agentId: "agent-limit", customerId: limitCustomer, threadId: null, reason: "r", change }),
      "error.crm.tooManyProposals",
    );
  });

  check("customer-delete", () => {
    const deleteCustomer = applyId({ kind: "customer-create", customer: { name: "Delete", currency: "USD" } });
    apply({ kind: "customer-delete", customerId: deleteCustomer });
    missing(() => store.customer(deleteCustomer), "error.crm.customerMissing");
  });

  check("source-actor", () => {
    const planCustomer = applyId({ kind: "customer-create", customer: { name: "Actor", currency: "USD" } });
    applyId({
      kind: "plan-create",
      plan: { customerId: planCustomer, name: "Actor", amountMinor: 100, every: "month", startsOn: "2026-04-01" },
    });
    const payment = store.payments({ state: "open", customerId: planCustomer }).payments[0];
    assert.ok(payment);
    const sourceActor = { kind: "source" as const, id: "stripe", name: null };
    const result = new CrmWrite(store, sourceActor, null).apply({
      kind: "payment-paid",
      paymentIds: [payment.id],
      paidAt: "2026-04-02T00:00:00.000Z",
    });
    assert.equal(result.ok, true);
    assert.ok(store.activity({ customerId: planCustomer }).activity.some((item) => item.actor.kind === "source"));
  });
} finally {
  database.close();
  await rm(root, { recursive: true, force: true });
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(OUT, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} crm store case(s) differ. See ${join(OUT, "report.json")}`);
}
