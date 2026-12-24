import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeDocument, requireNative } from "../src/backend/native-request";
import { bridgeValue } from "../src/backend/rust-backend";

const out = join(import.meta.dirname, "..", ".openbot-build", "provider-accounts-state-native-e2e");
mkdirSync(out, { recursive: true });

function call<T>(payload: DynamicRecord): T {
  return requireNative(nativeDocument<T>("json", JSON.stringify(bridgeValue(payload))));
}

const created = call<{ readonly instance: number }>({ op: "providerAccounts.create" });
const instance = created.instance;
assert.equal(call<boolean>({ op: "providerAccounts.removingHas", instance, key: "codex\u0000acc-1" }), false);
call<null>({ op: "providerAccounts.removingAdd", instance, key: "codex\u0000acc-1" });
assert.equal(call<boolean>({ op: "providerAccounts.removingHas", instance, key: "codex\u0000acc-1" }), true);
call<null>({ op: "providerAccounts.removingDelete", instance, key: "codex\u0000acc-1" });
assert.equal(call<boolean>({ op: "providerAccounts.removingHas", instance, key: "codex\u0000acc-1" }), false);
assert.equal(call<boolean>({ op: "providerAccounts.addedHas", instance, accountId: "acc-1" }), false);
call<null>({ op: "providerAccounts.addedAdd", instance, accountId: "acc-1" });
assert.equal(call<boolean>({ op: "providerAccounts.addedHas", instance, accountId: "acc-1" }), true);
call<null>({ op: "providerAccounts.addedDelete", instance, accountId: "acc-1" });
assert.equal(call<boolean>({ op: "providerAccounts.addedHas", instance, accountId: "acc-1" }), false);
assert.equal(call<boolean>({ op: "providerAccounts.codeSignInHas", instance, accountId: "acc-1" }), false);
call<null>({ op: "providerAccounts.codeSignInAdd", instance, accountId: "acc-1" });
assert.equal(call<boolean>({ op: "providerAccounts.codeSignInHas", instance, accountId: "acc-1" }), true);
call<null>({ op: "providerAccounts.codeSignInDelete", instance, accountId: "acc-1" });
assert.equal(call<boolean>({ op: "providerAccounts.codeSignInHas", instance, accountId: "acc-1" }), false);
assert.equal(
  call<{ error: string | null } | null>({ op: "providerAccounts.codeResultGet", instance, accountId: "acc-1" }),
  null,
);
call<null>({ op: "providerAccounts.codeResultSet", instance, accountId: "acc-1", value: { error: null } });
assert.deepEqual(
  call<{ error: string | null } | null>({ op: "providerAccounts.codeResultGet", instance, accountId: "acc-1" }),
  { error: null },
);
call<null>({ op: "providerAccounts.codeResultSet", instance, accountId: "acc-1", value: { error: "bad" } });
assert.deepEqual(
  call<{ error: string | null } | null>({ op: "providerAccounts.codeResultGet", instance, accountId: "acc-1" }),
  { error: "bad" },
);
call<null>({ op: "providerAccounts.codeResultDelete", instance, accountId: "acc-1" });
assert.equal(
  call<{ error: string | null } | null>({ op: "providerAccounts.codeResultGet", instance, accountId: "acc-1" }),
  null,
);
interface UsageRecord {
  readonly limit: { readonly id: string };
  readonly resetCredits: number | null | undefined;
}
interface ModelItem {
  readonly id: string;
}
assert.equal(call<UsageRecord | null>({ op: "providerAccounts.usageGet", instance, accountId: "acc-1" }), null);
call<null>({
  op: "providerAccounts.usageSet",
  instance,
  accountId: "acc-1",
  value: { limit: { id: "codex" }, resetCredits: 5 },
});
assert.deepEqual(call<UsageRecord | null>({ op: "providerAccounts.usageGet", instance, accountId: "acc-1" }), {
  limit: { id: "codex" },
  resetCredits: 5,
});
call<null>({ op: "providerAccounts.usageDelete", instance, accountId: "acc-1" });
assert.equal(call<UsageRecord | null>({ op: "providerAccounts.usageGet", instance, accountId: "acc-1" }), null);
assert.equal(call<ModelItem[] | null>({ op: "providerAccounts.modelsGet", instance, accountId: "acc-1" }), null);
assert.equal(call<number>({ op: "providerAccounts.modelsRevisionGet", instance }), 0);
assert.equal(
  call<boolean>({
    op: "providerAccounts.modelsSet",
    instance,
    accountId: "acc-1",
    models: [{ id: "m1" }],
  }),
  true,
);
assert.equal(call<number>({ op: "providerAccounts.modelsRevisionGet", instance }), 1);
assert.equal(
  call<boolean>({
    op: "providerAccounts.modelsSet",
    instance,
    accountId: "acc-1",
    models: [{ id: "m1" }],
  }),
  false,
);
assert.equal(call<number>({ op: "providerAccounts.modelsRevisionGet", instance }), 1);
assert.deepEqual(call<ModelItem[] | null>({ op: "providerAccounts.modelsGet", instance, accountId: "acc-1" }), [
  { id: "m1" },
]);
assert.equal(
  call<boolean>({
    op: "providerAccounts.modelsSet",
    instance,
    accountId: "acc-1",
    models: [{ id: "m2" }],
  }),
  true,
);
assert.equal(call<number>({ op: "providerAccounts.modelsRevisionGet", instance }), 2);
assert.equal(call<boolean>({ op: "providerAccounts.modelsDelete", instance, accountId: "acc-1" }), true);
assert.equal(call<number>({ op: "providerAccounts.modelsRevisionGet", instance }), 3);
assert.equal(call<boolean>({ op: "providerAccounts.modelsDelete", instance, accountId: "acc-1" }), false);
assert.equal(call<number>({ op: "providerAccounts.modelsRevisionGet", instance }), 3);
interface AccountState {
  readonly state: string;
  readonly email: string | null;
  readonly organization: string | null;
  readonly message: string | null;
  readonly usesApiKey: boolean;
  readonly checkedAt: number;
}
assert.equal(call<boolean>({ op: "providerAccounts.stateHas", instance, accountId: "acc-1" }), false);
assert.equal(call<AccountState | null>({ op: "providerAccounts.stateGet", instance, accountId: "acc-1" }), null);
const accountState: AccountState = {
  state: "connected",
  email: null,
  organization: null,
  message: null,
  usesApiKey: false,
  checkedAt: 100,
};
call<null>({ op: "providerAccounts.stateSet", instance, accountId: "acc-1", state: accountState });
assert.equal(call<boolean>({ op: "providerAccounts.stateHas", instance, accountId: "acc-1" }), true);
assert.deepEqual(
  call<AccountState | null>({ op: "providerAccounts.stateGet", instance, accountId: "acc-1" }),
  accountState,
);
call<null>({ op: "providerAccounts.stateDelete", instance, accountId: "acc-1" });
assert.equal(call<boolean>({ op: "providerAccounts.stateHas", instance, accountId: "acc-1" }), false);
call<null>({ op: "providerAccounts.drop", instance });
const report = { ok: true, cases: 12 };
writeFileSync(join(out, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report)}\n`);
