import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  type DashboardCard,
  type DashboardCardBody,
  dashboardChartSource,
  dashboardChartType,
} from "@openbot/contracts/ipc";
import type { DashboardCardKind, DashboardRefreshPlan } from "@openbot/contracts/ipc";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { NativeRecord } from "../src/backend/native-protocol-types";
import { nativeAdapter } from "../src/backend/native-request";

type DashboardChangeShape = NativeRecord<"DashboardChangeShape", [DashboardRefreshPlan, DashboardCardBody]>;
type ListedCardNative = NativeRecord<"ListedCardNative", [DashboardCardKind]>;

const native = nativeAdapter("agent/dashboard-tools");

function bodyFromNative(args: ArgsFixture): ReferenceResult | undefined {
  const chartSource = args.chart === undefined ? null : dashboardChartSource(args.chart);
  const result = native.api.bodyFrom(args.chart, args.number, args.text, args.caption, chartSource);
  if (!result) return undefined;
  if (result.kind === "none") return null;
  return result.kind === "error" ? { error: result.message } : { body: result.body };
}

const OUT = resolve(import.meta.dirname, "../.openbot-build/dashboard-tools-parity-e2e");

function libraryFile():
  | "openbot_dashboard_tools.dll"
  | "libopenbot_dashboard_tools.dylib"
  | "libopenbot_dashboard_tools.so" {
  if (process.platform === "win32") return "openbot_dashboard_tools.dll";
  if (process.platform === "darwin") return "libopenbot_dashboard_tools.dylib";
  return "libopenbot_dashboard_tools.so";
}

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

interface ArgsFixture {
  readonly chart?: string;
  readonly number?: string;
  readonly text?: string;
  readonly caption?: string;
}

type ReferenceResult = { readonly body: DashboardCardBody } | { readonly error: string } | null;

function referenceBody(args: ArgsFixture): ReferenceResult {
  const given = [args.chart, args.number, args.text].filter((value) => value !== undefined).length;
  if (args.caption !== undefined && args.number === undefined) return { error: "Give caption only with number." };
  if (given === 0) return null;
  if (given > 1) return { error: "Give exactly one of chart, number or text." };
  if (args.chart !== undefined) return { body: { kind: "chart", source: dashboardChartSource(args.chart) } };
  if (args.number !== undefined)
    return {
      body:
        args.caption === undefined
          ? { kind: "stat", value: args.number }
          : { kind: "stat", value: args.number, caption: args.caption },
    };
  return { body: { kind: "text", text: args.text ?? "" } };
}

const CASES: readonly { readonly name: string; readonly args: ArgsFixture }[] = [
  { name: "body-none", args: {} },
  { name: "body-caption-only", args: { caption: "cap" } },
  { name: "body-caption-with-text", args: { caption: "cap", text: "hello" } },
  { name: "body-number-only", args: { number: "42" } },
  { name: "body-number-caption", args: { number: "42", caption: "answer" } },
  { name: "body-text-only", args: { text: "hello world" } },
  { name: "body-text-empty", args: { text: "" } },
  { name: "body-chart-only", args: { chart: "line\nx,y\n1,2" } },
  { name: "body-chart-empty", args: { chart: "" } },
  { name: "body-two-kinds", args: { number: "1", text: "x" } },
  { name: "body-chart-and-number", args: { chart: "line", number: "1" } },
  { name: "body-caption-and-chart", args: { chart: "line", caption: "c" } },
];

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_DASHBOARD_TOOLS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `dashboard tools library not found at ${libraryPath}`);

  for (const entry of CASES) {
    const expected = referenceBody(entry.args);
    const native = bodyFromNative(entry.args);
    assert.notEqual(native, undefined, `${entry.name} native engaged`);
    results.push({ name: entry.name, pass: JSON.stringify(expected) === JSON.stringify(native) });
    process.env.OPENBOT_DASHBOARD_TOOLS_DISABLED = "1";
    const disabled = bodyFromNative(entry.args);
    delete process.env.OPENBOT_DASHBOARD_TOOLS_DISABLED;
    assert.equal(disabled, undefined, `${entry.name} disabled fallback`);
  }

  const referencePlan = (
    shape: DashboardChangeShape,
  ): { readonly change: DynamicRecord; readonly body?: DashboardCardBody } | { readonly error: string } => {
    if (shape.bodyError !== null) return { error: shape.bodyError };
    const needsCardId = { error: `${shape.action} needs cardId.` };
    switch (shape.action) {
      case "add": {
        if (shape.body === null) return { error: "add needs one of chart, number or text." };
        if (shape.title === null) return { error: "add needs title." };
        if (shape.refreshDefined && shape.refresh === null) return { error: "add takes refresh only as an object." };
        return {
          change: {
            type: "add",
            card: {
              agentId: shape.agentId,
              title: shape.title,
              body: shape.body,
              ...(shape.cols === null ? {} : { cols: shape.cols }),
              ...(shape.rows === null ? {} : { rows: shape.rows }),
              ...(shape.request === null ? {} : { request: shape.request }),
              ...(shape.refresh === null ? {} : { refresh: shape.refresh }),
              ...(shape.beforeDefined ? { beforeCardId: shape.before } : {}),
            },
          },
          body: shape.body,
        };
      }
      case "update": {
        if (shape.cardId === null) return needsCardId;
        if (shape.body === null && shape.title === null && shape.request === null && !shape.refreshDefined)
          return { error: "update needs title, request, refresh, or one of chart, number or text." };
        return {
          change: {
            type: "update",
            cardId: shape.cardId,
            patch: {
              ...(shape.title === null ? {} : { title: shape.title }),
              ...(shape.body === null ? {} : { body: shape.body }),
              ...(shape.request === null ? {} : { request: shape.request }),
              ...(shape.refreshDefined ? { refresh: shape.refresh } : {}),
            },
          },
          ...(shape.body === null ? {} : { body: shape.body }),
        };
      }
      case "move":
        return shape.cardId === null
          ? needsCardId
          : { change: { type: "move", cardId: shape.cardId, beforeCardId: shape.before } };
      case "resize":
        if (shape.cardId === null) return needsCardId;
        return shape.cols === null || shape.rows === null
          ? { error: "resize needs cols and rows." }
          : { change: { type: "resize", cardId: shape.cardId, cols: shape.cols, rows: shape.rows } };
      case "remove":
        return shape.cardId === null ? needsCardId : { change: { type: "remove", cardId: shape.cardId } };
      default:
        return { error: "list changes nothing." };
    }
  };

  interface PlanArgs extends ArgsFixture {
    readonly action: string;
    readonly cardId?: string;
    readonly title?: string;
    readonly cols?: number;
    readonly rows?: number;
    readonly request?: string;
    readonly before?: string | null;
    readonly refresh?: { readonly command: string; readonly everySeconds: number } | null;
  }

  const planCases: readonly { readonly name: string; readonly args: PlanArgs }[] = [
    {
      name: "plan-add-full",
      args: { action: "add", title: "T", text: "hello", cols: 2, rows: 3, request: "r", before: "c0" },
    },
    {
      name: "plan-add-refresh",
      args: { action: "add", title: "T", number: "5", refresh: { command: "curl x", everySeconds: 60 } },
    },
    { name: "plan-add-before-null", args: { action: "add", title: "T", number: "5", before: null } },
    { name: "plan-add-no-body", args: { action: "add", title: "T" } },
    { name: "plan-add-no-title", args: { action: "add", text: "hi" } },
    { name: "plan-add-refresh-null", args: { action: "add", title: "T", text: "hi", refresh: null } },
    { name: "plan-add-body-error", args: { action: "add", title: "T", chart: "line", text: "hi" } },
    { name: "plan-update-title", args: { action: "update", cardId: "c1", title: "New" } },
    { name: "plan-update-body", args: { action: "update", cardId: "c1", number: "7", caption: "cap" } },
    { name: "plan-update-refresh-null", args: { action: "update", cardId: "c1", refresh: null } },
    { name: "plan-update-empty", args: { action: "update", cardId: "c1" } },
    { name: "plan-update-no-card", args: { action: "update", title: "New" } },
    { name: "plan-move", args: { action: "move", cardId: "c1", before: "c2" } },
    { name: "plan-move-no-before", args: { action: "move", cardId: "c1" } },
    { name: "plan-move-no-card", args: { action: "move" } },
    { name: "plan-resize", args: { action: "resize", cardId: "c1", cols: 2, rows: 4 } },
    { name: "plan-resize-missing-dims", args: { action: "resize", cardId: "c1", cols: 2 } },
    { name: "plan-remove", args: { action: "remove", cardId: "c1" } },
    { name: "plan-list", args: { action: "list" } },
  ];
  for (const entry of planCases) {
    const bodyResult = entry.args.action === "add" || entry.args.action === "update" ? referenceBody(entry.args) : null;
    const shape: DashboardChangeShape = {
      action: entry.args.action,
      agentId: "agent-1",
      cardId: entry.args.cardId ?? null,
      title: entry.args.title ?? null,
      cols: entry.args.cols ?? null,
      rows: entry.args.rows ?? null,
      request: entry.args.request ?? null,
      before: entry.args.before ?? null,
      beforeDefined: entry.args.before !== undefined,
      refresh: entry.args.refresh ?? null,
      refreshDefined: entry.args.refresh !== undefined,
      bodyError: bodyResult !== null && "error" in bodyResult ? bodyResult.error : null,
      body: bodyResult !== null && "body" in bodyResult ? bodyResult.body : null,
    };
    const expectedPlan = referencePlan(shape);
    const chartSource = entry.args.chart === undefined ? undefined : dashboardChartSource(entry.args.chart);
    const planned = native.decode("changeForNative", { op: "changeFor", ...entry.args, agentId: "agent-1", chartSource });
    const nativePlan =
      planned?.kind === "change"
        ? { change: planned.change, ...(planned.body ? { body: planned.body } : {}) }
        : planned && { error: planned.message };
    assert.notEqual(nativePlan, undefined, `${entry.name} native engaged`);
    results.push({ name: entry.name, pass: JSON.stringify(expectedPlan) === JSON.stringify(nativePlan) });
  }

  const failureTexts: Record<string, string> = {
    gone: "The card or its update changed before the run ended.",
    exit: "The command exited with an error. Run it in a shell to see why.",
    timeout: "The command did not end in 20 seconds.",
    output:
      "The command output did not fit the card: a chart needs chart block lines, a number its value on the first line and an optional caption on the second line.",
    start: "The command could not start.",
  };
  const referenceListed = (card: DashboardCard, agentId: string, withSource: boolean): ListedCardNative => {
    const content =
      card.body.kind === "chart"
        ? { chartType: dashboardChartType(card.body), ...(withSource ? { chart: card.body.source } : {}) }
        : card.body.kind === "stat"
          ? { number: card.body.value, ...(card.body.caption === undefined ? {} : { caption: card.body.caption }) }
          : { text: card.body.text };
    return {
      cardId: card.id,
      title: card.title,
      kind: card.body.kind,
      ...content,
      cols: card.cols,
      rows: card.rows,
      madeByYou: card.agentId === agentId,
      ...(card.request === undefined ? {} : { request: card.request }),
      ...(card.refresh === undefined
        ? {}
        : {
            refresh: {
              everySeconds: card.refresh.everySeconds,
              ...(card.agentId === agentId && card.refresh.command !== undefined
                ? { command: card.refresh.command }
                : {}),
              ...(card.refresh.failure === undefined ? {} : { lastRunFailed: failureTexts[card.refresh.failure] }),
            },
          }),
      updatedAt: card.updatedAt,
    };
  };
  const cardFixture = (overrides: Partial<DashboardCard>): DashboardCard => ({
    id: "card-1",
    agentId: "agent-1",
    title: "Title",
    body: { kind: "text", text: "hello" },
    cols: 2,
    rows: 3,
    updatedAt: "2026-01-01T00:00:00.000Z",
    ...overrides,
  });
  const listedCases: readonly {
    readonly name: string;
    readonly cards: DashboardCard[];
    readonly withSource: boolean;
  }[] = [
    { name: "listed-empty", cards: [], withSource: false },
    { name: "listed-text-plain", cards: [cardFixture({})], withSource: false },
    {
      name: "listed-chart-source",
      cards: [cardFixture({ body: { kind: "chart", source: "type: line\nx,y\n1,2" } })],
      withSource: true,
    },
    {
      name: "listed-chart-no-source",
      cards: [cardFixture({ body: { kind: "chart", source: "type: line\nx,y\n1,2" } })],
      withSource: false,
    },
    {
      name: "listed-stat-caption",
      cards: [cardFixture({ body: { kind: "stat", value: "42", caption: "answer" }, request: "why" })],
      withSource: false,
    },
    {
      name: "listed-refresh-own",
      cards: [
        cardFixture({
          refresh: { everySeconds: 60, command: "curl x" },
        }),
      ],
      withSource: false,
    },
    {
      name: "listed-refresh-other-agent",
      cards: [
        cardFixture({
          agentId: "agent-2",
          refresh: { everySeconds: 30, command: "secret-cmd" },
        }),
      ],
      withSource: false,
    },
    ...(["exit", "timeout", "output", "start"] as const).map((failure) => ({
      name: `listed-refresh-failure-${failure}`,
      cards: [cardFixture({ refresh: { everySeconds: 10, failure } })],
      withSource: false,
    })),
  ];
  for (const entry of listedCases) {
    const expectedListed = entry.cards.map((card) => referenceListed(card, "agent-1", entry.withSource));
    const nativeListed = native.api.listedCards(
      "agent-1",
      entry.withSource,
      entry.cards.map((card) => ({ ...card, chartType: dashboardChartType(card.body) })),
    );
    assert.notEqual(nativeListed, undefined, `${entry.name} native engaged`);
    results.push({ name: entry.name, pass: JSON.stringify(expectedListed) === JSON.stringify(nativeListed) });
  }

  const failed = results.filter((entry) => !entry.pass);
  const report = { ok: failed.length === 0, libraryPath, total: results.length, failed: failed.length, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
  if (failed.length > 0) process.exit(1);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
