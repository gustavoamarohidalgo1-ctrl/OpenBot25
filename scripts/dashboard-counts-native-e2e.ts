import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DashboardStore } from "../src/backend/dashboard-store";
import { runCauseEffect } from "../src/backend/effect-boundary";

const outDir = join(import.meta.dir, "..", ".openbot-build", "dashboard-counts-native-e2e");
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

{
  const directory = await mkdtemp(join(tmpdir(), "openbot-dashboard-counts-"));
  const store = new DashboardStore(join(directory, "openbot-dashboard-v1.json"));
  await runCauseEffect(store.initialize());
  await runCauseEffect(
    store.mutate({
      type: "add",
      card: { id: "card-1", agentId: "agent-a", title: "One", body: { kind: "text", text: "hello" } },
    }),
  );
  await runCauseEffect(
    store.mutate({
      type: "add",
      card: { id: "card-2", agentId: "agent-b", title: "Two", body: { kind: "text", text: "world" } },
    }),
  );
  await runCauseEffect(
    store.mutate({
      type: "add",
      card: { id: "card-3", agentId: "agent-a", title: "Three", body: { kind: "text", text: "again" } },
    }),
  );
  const keepCalls: string[] = [];
  const kept = store.cardCount((agentId) => {
    keepCalls.push(agentId);
    return agentId === "agent-a";
  });
  record(
    "wired:card-count-with-thunk",
    kept === 2 && JSON.stringify(keepCalls) === JSON.stringify(["agent-a", "agent-b", "agent-a"]),
    true,
  );
  record("wired:card-count-no-thunk", store.cardCount() === 3, true);
  const afterRemove = await runCauseEffect(store.removeAgent("agent-a"));
  record("wired:remove-agent", afterRemove.cards.length === 1 && afterRemove.cards[0]?.agentId === "agent-b", true);
  await runCauseEffect(
    store.mutate({
      type: "add",
      card: { id: "card-4", agentId: "agent-gone", title: "Gone", body: { kind: "text", text: "bye" } },
    }),
  );
  await runCauseEffect(store.reconcileAgents(new Set(["agent-b"])));
  const snapshot = store.getSnapshot();
  record("wired:reconcile-removes-gone", snapshot.cards.length === 1 && snapshot.cards[0]?.agentId === "agent-b", true);
  for (const [id, agentId] of [
    ["card-5", "café"],
    ["card-6", "año 😀"],
  ] as const) {
    await runCauseEffect(
      store.mutate({ type: "add", card: { id, agentId, title: "Canción", body: { kind: "text", text: "sí" } } }),
    );
  }
  record("spanish:card-count", store.cardCount((agentId) => agentId === "café") === 1, true);
  await runCauseEffect(store.reconcileAgents(new Set(["agent-b", "año 😀"])));
  record("spanish:reconcile", store.getSnapshot().cards.map((card) => card.agentId).join() === "agent-b,año 😀", true);
  const afterSpanishRemove = await runCauseEffect(store.removeAgent("año 😀"));
  record("spanish:remove-agent", afterSpanishRemove.cards.map((card) => card.agentId).join() === "agent-b", true);
  await runCauseEffect(store.flush());
}

async function storeOf(agentIds: readonly string[]): Promise<DashboardStore> {
  const directory = await mkdtemp(join(tmpdir(), "openbot-dashboard-counts-"));
  const store = new DashboardStore(join(directory, "openbot-dashboard-v1.json"));
  await runCauseEffect(store.initialize());
  for (const [index, agentId] of agentIds.entries()) {
    await runCauseEffect(
      store.mutate({
        type: "add",
        card: { id: `card-${index}`, agentId, title: "One", body: { kind: "text", text: "hello" } },
      }),
    );
  }
  return store;
}

const shownIds = (store: DashboardStore) => store.getSnapshot().cards.map((card) => card.id);

{
  const calls: string[] = [];
  const count = (await storeOf(["a1", "a2", "a1", "a3"])).cardCount((agentId) => {
    calls.push(agentId);
    return agentId !== "a2";
  });
  record("count:mixed-verdicts", count === 3 && calls.join() === "a1,a2,a1,a3", true);
  record("count:empty", (await storeOf([])).cardCount(() => true) === 0, true);
}

{
  const present = await storeOf(["a1", "a2", "a1", "a3"]);
  await runCauseEffect(present.removeAgent("a1"));
  record("filter:present", shownIds(present).join() === "card-1,card-3", true);
  const absent = await storeOf(["a1", "a2"]);
  const { revision } = absent.getSnapshot();
  await runCauseEffect(absent.removeAgent("zz"));
  record("filter:absent", shownIds(absent).join() === "card-0,card-1" && absent.getSnapshot().revision === revision, true);
}

for (const { name, agentIds, living, left } of [
  { name: "gone:mixed-first-seen", agentIds: ["a1", "a2", "a1", "a3", "a2"], living: ["a1"], left: "card-0,card-2" },
  { name: "gone:all-living", agentIds: ["a1", "a2"], living: ["a1", "a2"], left: "card-0,card-1" },
  { name: "gone:none-living", agentIds: ["a1", "a2"], living: [], left: "" },
]) {
  const store = await storeOf(agentIds);
  await runCauseEffect(store.reconcileAgents(new Set<string>(living)));
  record(name, shownIds(store).join() === left, true);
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
  throw new Error(`${report.failed} dashboard counts case(s) differ. See ${join(outDir, "report.json")}`);
}
