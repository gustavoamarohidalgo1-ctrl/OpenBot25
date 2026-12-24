import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { MAX_PROVIDER_ACCOUNTS, PROVIDER_ACCOUNT_LABEL_MAX_LENGTH } from "@openbot/contracts/ipc";
import { Effect } from "effect";
import { ProviderAccountStore } from "../src/backend/agent/provider-account-store";

const OUT = resolve(import.meta.dirname, "../.openbot-build/provider-account-store-native-e2e");
const account = { id: "a0123456789abcdef", provider: "codex", label: null };
const file = { version: 1, accounts: [account], defaultLabels: { codex: "café 😀" } };
const label = (length: number) => ({ ...file, accounts: [{ ...account, label: "x".repeat(length) }] });
const pool = (leftOut: string[]) => ({ ...file, pools: { codex: { leftOut } } });

const cases = [
  { name: "account", value: file, accepted: true },
  { name: "longest-label", value: label(PROVIDER_ACCOUNT_LABEL_MAX_LENGTH), accepted: true },
  { name: "label-too-long", value: label(PROVIDER_ACCOUNT_LABEL_MAX_LENGTH + 1), accepted: false },
  { name: "pool", value: pool(["default", account.id]), accepted: true },
  { name: "pool-too-large", value: pool(Array(MAX_PROVIDER_ACCOUNTS + 1).fill("default")), accepted: false },
  { name: "pool-account-name", value: pool(["../secret"]), accepted: false },
  { name: "account-id", value: { ...file, accounts: [{ ...account, id: "a1" }] }, accepted: false },
  { name: "acp-provider", value: { ...file, accounts: [{ ...account, provider: "acp" }] }, accepted: false },
  { name: "version", value: { ...file, version: 2 }, accepted: false },
  { name: "not-an-object", value: [], accepted: false },
  { name: "missing-label", value: { ...file, accounts: [{ id: account.id, provider: "codex" }] }, accepted: false },
  { name: "bad-id", value: { ...file, accounts: [{ ...account, id: "xyz" }] }, accepted: false },
  {
    name: "excess-keys",
    value: { ...file, accounts: [{ ...account, extra: 1 }], extraTop: 1 },
    accepted: true,
  },
];

const folder = await mkdtemp(join(tmpdir(), "openbot-provider-accounts-"));
const results: { name: string; pass: boolean }[] = [];
try {
  for (const { name, value, accepted } of cases) {
    const path = join(folder, `${name}.json`);
    await writeFile(path, JSON.stringify(value));
    const store = new ProviderAccountStore(path, folder);
    await Effect.runPromise(store.load());
    const pass = store.list().length === (accepted ? 1 : 0) && store.defaultLabel("codex") === (accepted ? "café 😀" : null);
    assert.equal(await readFile(path, "utf8"), JSON.stringify(value));
    results.push({ name, pass });
    if (name === "excess-keys") {
      results.push({ name: "excess-keys-stripped", pass: isDeepStrictEqual(store.list(), [account]) });
    }
  }
  const strategy = "round-robin";
  const poolCases = [
    {
      name: "without-pool-removes",
      pools: {
        codex: { leftOut: ["default", account.id], strategy },
        claude: { leftOut: [account.id] },
      },
      expected: { codex: { leftOut: ["default"], strategy }, claude: { leftOut: [] } },
    },
    {
      name: "without-pool-no-match",
      pools: { codex: { leftOut: ["default"] } },
      expected: { codex: { leftOut: ["default"] } },
    },
    { name: "without-pool-empty", pools: {}, expected: {} },
  ];
  for (const { name, pools, expected } of poolCases) {
    const path = join(folder, `${name}.json`);
    await writeFile(path, JSON.stringify({ ...file, pools, liveVoiceAccount: "default" }));
    const store = new ProviderAccountStore(path, folder);
    await Effect.runPromise(store.load());
    const loaded = isDeepStrictEqual(store.pool("codex")?.leftOut, pools.codex?.leftOut);
    const [stored] = store.list();
    assert.ok(stored);
    await Effect.runPromise(store.remove(stored));
    const saved = JSON.parse(await readFile(path, "utf8"));
    results.push({
      name,
      pass:
        loaded &&
        store.liveVoiceAccount() === "default" &&
        saved.accounts.length === 0 &&
        isDeepStrictEqual(saved.pools, expected),
    });
  }
} finally {
  await rm(folder, { recursive: true, force: true });
}

const failed = results.filter((entry) => !entry.pass);
await mkdir(OUT, { recursive: true });
const report = { ok: failed.length === 0, total: results.length, failed: failed.length, results };
await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (failed.length > 0) throw new Error(`Provider account cases failed: ${failed.map((entry) => entry.name).join(", ")}`);
