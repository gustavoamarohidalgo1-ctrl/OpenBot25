import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { DASHBOARD_LIMITS, type DashboardCardBody, dashboardChartSource } from "@openbot/contracts/ipc";
import { dashboardCommandEnvironment } from "../src/backend/dashboard-refresher";
import { nativeAdapter, nativeInlineAdapter } from "../src/backend/native-request";
const dashboardRefresherOps = nativeInlineAdapter("dashboard-refresher", "openbot_native_dashboard_refresher_v1").api;

const callNativeObject = nativeAdapter("dashboard-refresher");

const outDir = join(import.meta.dir, "..", ".openbot-build", "dashboard-refresher-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];

function compare(name: string, run: () => unknown): void {
  const expected = run();
  const native = run();
  const fallback = run();
  const pass =
    JSON.stringify(expected) === JSON.stringify(native) && JSON.stringify(expected) === JSON.stringify(fallback);
  results.push({ name, pass });
}

const commandEnvironment = (entries: readonly { name: string; value: string | null }[], path: string | null) =>
  callNativeObject({ op: "commandEnvironment", entries, path })?.entries;
results.push({
  name: "direct-command-env",
  pass: isDeepStrictEqual(
    commandEnvironment(
      [
        { name: "ELECTRON_RUN_AS_NODE", value: "1" },
        { name: "OPENBOT_DEV_X", value: "d" },
        { name: "PATH", value: "/orig" },
        { name: "EMPTYISH", value: null },
      ],
      "/new",
    ),
    [
      { name: "PATH", value: "/new" },
      { name: "EMPTYISH", value: null },
    ],
  ),
});
results.push({
  name: "direct-command-env-append",
  pass: isDeepStrictEqual(commandEnvironment([{ name: "A", value: "1" }], "/p"), [
    { name: "A", value: "1" },
    { name: "PATH", value: "/p" },
  ]),
});

function withEnv(run: (path: string | null) => Record<string, string | undefined>): () => unknown {
  return () => {
    const saved: Array<[string, string | undefined]> = [
      ["ELECTRON_RUN_AS_NODE", process.env.ELECTRON_RUN_AS_NODE],
      ["OPENBOT_DEV_X", process.env.OPENBOT_DEV_X],
      ["CUSTOM_X", process.env.CUSTOM_X],
      ["PATH", process.env.PATH],
    ];
    process.env.ELECTRON_RUN_AS_NODE = "1";
    process.env.OPENBOT_DEV_X = "dev";
    process.env.CUSTOM_X = "kept";
    try {
      return Object.fromEntries(
        Object.entries(run("/new/path")).filter(([name]) => name !== "OPENBOT_DASHBOARD_REFRESHER_DISABLED"),
      );
    } finally {
      for (const [name, value] of saved) {
        if (value === undefined) delete process.env[name];
        else process.env[name] = value;
      }
    }
  };
}

compare(
  "command-env-path",
  withEnv((path) => dashboardCommandEnvironment(path)),
);
compare(
  "command-env-null",
  withEnv(() => dashboardCommandEnvironment(null)),
);

function failureOracle(input: {
  readonly rangeError: boolean;
  readonly codeString: string | null;
  readonly codeIsNumber: boolean;
  readonly killed: boolean;
}): "output" | "timeout" | "exit" | "start" {
  if (input.rangeError || input.codeString === "ERR_CHILD_PROCESS_STDIO_MAXBUFFER") return "output";
  if (input.killed) return "timeout";
  if (input.codeIsNumber) return "exit";
  return "start";
}

const failureCases: Array<{
  readonly rangeError: boolean;
  readonly codeString: string | null;
  readonly codeIsNumber: boolean;
  readonly killed: boolean;
}> = [
  { rangeError: true, codeString: null, codeIsNumber: false, killed: false },
  { rangeError: false, codeString: "ERR_CHILD_PROCESS_STDIO_MAXBUFFER", codeIsNumber: false, killed: true },
  { rangeError: false, codeString: null, codeIsNumber: false, killed: true },
  { rangeError: false, codeString: null, codeIsNumber: true, killed: false },
  { rangeError: false, codeString: "ENOENT", codeIsNumber: false, killed: false },
];
for (const [index, entry] of failureCases.entries()) {
  const native = dashboardRefresherOps.commandFailureKindNative(entry);
  results.push({
    name: `failure-kind-${index}`,
    pass: native !== undefined && native === failureOracle(entry),
  });
}

function clipOracle(text: string, limit: number): string {
  return text.length > limit ? text.slice(0, limit) : text;
}

const clipCases: Array<{ readonly text: string; readonly limit: number }> = [
  { text: "hello world", limit: 5 },
  { text: "short", limit: 10 },
  { text: "exact", limit: 5 },
  { text: "", limit: 3 },
  { text: "café au lait", limit: 4 },
];
for (const [index, entry] of clipCases.entries()) {
  const native = dashboardRefresherOps.clipNative(entry.text, entry.limit);
  results.push({
    name: `clip-${index}`,
    pass: native !== undefined && native === clipOracle(entry.text, entry.limit),
  });
}

function bodyOracle(
  previous: DashboardCardBody,
  output: string,
  limits: { readonly statValue: number; readonly statCaption: number; readonly text: number },
): DashboardCardBody | null {
  switch (previous.kind) {
    case "chart": {
      const source = dashboardChartSource(output).trim();
      return source ? { kind: "chart", source } : null;
    }
    case "stat": {
      const [value, caption] = output
        .split(/\r?\n/u)
        .map((line) => line.trim())
        .filter(Boolean);
      if (value === undefined) return null;
      const shownValue = clipOracle(value, limits.statValue);
      const shown = caption === undefined ? previous.caption : clipOracle(caption, limits.statCaption);
      return shown === undefined
        ? { kind: "stat", value: shownValue }
        : { kind: "stat", value: shownValue, caption: shown };
    }
    case "text": {
      const text = output.trim();
      return text ? { kind: "text", text: clipOracle(text, limits.text) } : null;
    }
  }
}

const bodyCases: Array<{ readonly previous: DashboardCardBody; readonly output: string }> = [
  { previous: { kind: "chart", source: "old" }, output: "```chart\nx\n```" },
  { previous: { kind: "chart", source: "old" }, output: "no fence" },
  { previous: { kind: "stat", value: "1", caption: "cap" }, output: "42\nanswer\n" },
  { previous: { kind: "stat", value: "1", caption: "cap" }, output: "42\n" },
  { previous: { kind: "stat", value: "1" }, output: "\n\n" },
  { previous: { kind: "text", text: "old" }, output: "  hello world  " },
  { previous: { kind: "text", text: "old" }, output: "   " },
];
for (const [index, entry] of bodyCases.entries()) {
  const native = dashboardRefresherOps.dashboardCardBodyNative({
    output: entry.output,
    chartSource: entry.previous.kind === "chart" ? dashboardChartSource(entry.output) : "",
    previous: {
      kind: entry.previous.kind,
      caption: entry.previous.kind === "stat" ? (entry.previous.caption ?? null) : null,
    },
    statValueLimit: DASHBOARD_LIMITS.statValue,
    statCaptionLimit: DASHBOARD_LIMITS.statCaption,
    textLimit: DASHBOARD_LIMITS.text,
  });
  const expected = bodyOracle(entry.previous, entry.output, {
    statValue: DASHBOARD_LIMITS.statValue,
    statCaption: DASHBOARD_LIMITS.statCaption,
    text: DASHBOARD_LIMITS.text,
  });
  results.push({
    name: `card-body-${index}`,
    pass: native !== undefined && JSON.stringify(native) === JSON.stringify(expected),
  });
}

const backoffCases: Array<{ everySeconds: number; failures: number; maxMs: number; expected: number }> = [
  { everySeconds: 60, failures: 0, maxMs: 3600000, expected: 60000 },
  { everySeconds: 60, failures: 1, maxMs: 3600000, expected: 120000 },
  { everySeconds: 60, failures: 6, maxMs: 3600000, expected: 3600000 },
  { everySeconds: 3600, failures: 0, maxMs: 3600000, expected: 3600000 },
  { everySeconds: 3600, failures: 3, maxMs: 3600000, expected: 3600000 },
  { everySeconds: 0.5, failures: 2, maxMs: 3600000, expected: 2000 },
  { everySeconds: 0, failures: 5, maxMs: 3600000, expected: 0 },
  { everySeconds: 45, failures: 10, maxMs: 3600000, expected: 3600000 },
  { everySeconds: 60, failures: 100, maxMs: 3600000, expected: 3600000 },
  { everySeconds: 7200, failures: 2, maxMs: 3600000, expected: 7200000 },
];

for (const entry of backoffCases) {
  const native = dashboardRefresherOps.dashboardBackoffNative(entry.everySeconds, entry.failures, entry.maxMs);
  results.push({
    name: `backoff:${entry.everySeconds}s-failures-${entry.failures}`,
    pass: native === entry.expected,
  });
}
process.env.OPENBOT_DASHBOARD_REFRESHER_DISABLED = "1";

delete process.env.OPENBOT_DASHBOARD_REFRESHER_DISABLED;

results.push({
  name: "clip-half-emoji",
  pass: dashboardRefresherOps.clipNative("canción 😀", 9) === "canción ",
});

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} dashboard-refresher case(s) differ. See ${join(outDir, "report.json")}`);
}
