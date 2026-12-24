import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { shellReadPaths, shellWorkFolders, ThreadFileHistory } from "../src/backend/agent/thread-file-history";
import { nativeAdapter } from "../src/backend/native-request";

const { appendPaths, threadEntries } = nativeAdapter("agent/thread-file-history").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "thread-file-history-native-e2e");
mkdirSync(outDir, { recursive: true });

interface Results {
  name: string;
  pass: boolean;
}

const results: Results[] = [];

function record(name: string, pass: boolean): void {
  results.push({ name, pass });
}

function same(left: unknown, right: unknown): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function checkPaths(
  name: string,
  expected: string[],
  wired: string[],
): void {
  record(name, same(wired, expected));
}

function bash(command: string) {
  return { type: "toolCall", name: "Bash", status: "completed", command };
}

const home = homedir();

const readCases: Array<{ name: string; item: unknown; expected: string[] }> = [
  {
    name: "bash-quoted-home-glob",
    item: bash('cat /work/a.txt "/work/b c.txt" ~/d.txt /work/*.log relative.txt'),
    expected: ["/work/a.txt", "/work/b c.txt", `${home}/d.txt`],
  },
  {
    name: "bash-home-forms",
    item: bash(`head $HOME/x.txt \${HOME}/y.txt ~ ~/z.txt`),
    expected: [`${home}/x.txt`, `${home}/y.txt`, `${home}/z.txt`],
  },
  {
    name: "bash-escapes",
    item: bash('cat /work/a\\ b.txt "/work/c\\"d.txt"'),
    expected: ["/work/a b.txt", '/work/c"d.txt'],
  },
  {
    name: "bash-sed-in-place-skipped",
    item: bash("sed -i s/a/b/ /work/a.txt"),
    expected: [],
  },
  {
    name: "bash-multiple-read-commands",
    item: bash("cat /work/a.txt && head /work/b.txt; tail /work/c.txt"),
    expected: ["/work/a.txt", "/work/b.txt", "/work/c.txt"],
  },
  {
    name: "bash-remote",
    item: bash("ssh host cat /work/a.txt"),
    expected: [],
  },
  {
    name: "bash-nonascii",
    item: bash('cat /work/café.txt\u00a0"/work/año 👍.txt"'),
    expected: ["/work/café.txt", "/work/año 👍.txt"],
  },
  {
    name: "bash-not-completed",
    item: { type: "toolCall", name: "Bash", status: "failed", command: "cat /work/a.txt" },
    expected: [],
  },
  {
    name: "other-tool",
    item: { type: "toolCall", name: "Read", status: "completed", command: "cat /work/a.txt" },
    expected: [],
  },
  {
    name: "null-item",
    item: null,
    expected: [],
  },
  {
    name: "actions-read-join",
    item: {
      type: "commandExecution",
      status: "completed",
      cwd: "/work/proj",
      commandActions: [
        { type: "read", path: "src/a.txt" },
        { type: "write", path: "/work/b.txt" },
        { type: "read", path: "~/c.txt" },
        { type: "read", path: "./d.txt" },
        { type: "read", path: "../e.txt" },
        { type: "read" },
        null,
        "junk",
      ],
    },
    expected: ["/work/proj/src/a.txt", `${home}/c.txt`, "/work/proj/d.txt", "/work/e.txt"],
  },
  {
    name: "actions-read-no-cwd",
    item: {
      type: "commandExecution",
      status: "completed",
      commandActions: [{ type: "read", path: "rel/a.txt" }],
    },
    expected: ["rel/a.txt"],
  },
];

for (const entry of readCases) {
  checkPaths(`read:${entry.name}`, entry.expected, shellReadPaths(entry.item));
}

const folderCases: Array<{ name: string; item: unknown; expected: string[] }> = [
  {
    name: "bash-folders-mixed",
    item: bash("cd /work/proj && ls src -la /work/other; grep foo /work/searchdir | cat /work/x"),
    expected: ["/work/proj", "/work/other", "/work/searchdir"],
  },
  {
    name: "bash-folders-home-glob",
    item: bash("cd ~/proj && find /work/a[1] -name x"),
    expected: [`${home}/proj`],
  },
  {
    name: "bash-folder-command-names",
    item: bash("pushd /work/a; Set-Location /work/b; Get-ChildItem /work/c"),
    expected: ["/work/a", "/work/b", "/work/c"],
  },
  {
    name: "bash-folders-empty-operands",
    item: bash("ls && cd"),
    expected: [],
  },
  {
    name: "bash-remote-folders",
    item: bash("ssh host ls /work"),
    expected: [],
  },
  {
    name: "bash-nonascii-folders",
    item: bash("cd /work/café"),
    expected: ["/work/café"],
  },
  {
    name: "actions-folders-join",
    item: {
      type: "commandExecution",
      status: "completed",
      cwd: "/work/proj",
      commandActions: [
        { type: "listFiles", path: "sub" },
        { type: "search", path: "/abs/dir" },
        { type: "read", path: "/skip.txt" },
      ],
    },
    expected: ["/work/proj", "/work/proj/sub", "/abs/dir"],
  },
  {
    name: "actions-folders-relative-cwd",
    item: {
      type: "commandExecution",
      status: "completed",
      cwd: "relproj",
      commandActions: [{ type: "listFiles", path: "sub" }],
    },
    expected: [],
  },
  {
    name: "actions-folders-no-cwd",
    item: {
      type: "commandExecution",
      status: "completed",
      commandActions: [{ type: "search", path: "/abs/dir" }],
    },
    expected: ["/abs/dir"],
  },
];

for (const entry of folderCases) {
  checkPaths(`folders:${entry.name}`, entry.expected, shellWorkFolders(entry.item));
}

function runScenario(): Record<string, string[]> {
  const history = new ThreadFileHistory();
  history.record("agent1", "t1", ["/a.txt", "/b.txt", "/c.txt"], ["/d1", "/d2"]);
  history.record("agent1", "t2", ["/e.txt"], ["/d3"]);
  history.record("agent2", "t9", ["/other.txt"], ["/od"]);
  history.record("agent1", "t1", ["/b.txt"], []);
  history.record("agent1", "t3", ["relative.txt", 42, null, "/f.txt"], []);
  return {
    t1Paths: [...history.paths("agent1", "t1")],
    allPaths: [...history.paths("agent1", null)],
    t2Folders: [...history.folders("agent1", "t2")],
    otherAgent: [...history.paths("agent2", "t1")],
    t3Paths: [...history.paths("agent1", "t3")],
    missingThread: [...history.paths("agent1", "nope")],
  };
}

function refuses(paths: unknown, folders: unknown): boolean {
  try {
    new ThreadFileHistory().record("agent1", "t1", paths, folders);
    return false;
  } catch {
    return true;
  }
}

record("class:not-array-refused", refuses(["/a.txt"], "notarray"));
record("append:not-array", refuses("nope", []));

const nativeScenario = runScenario();
record(
  "class:scenario",
  same(nativeScenario, {
    t1Paths: ["/e.txt", "/f.txt", "/a.txt", "/c.txt", "/b.txt"],
    allPaths: ["/e.txt", "/a.txt", "/c.txt", "/b.txt", "/f.txt"],
    t2Folders: ["/d1", "/d2", "/d3"],
    otherAgent: ["/other.txt"],
    t3Paths: ["/e.txt", "/a.txt", "/c.txt", "/b.txt", "/f.txt"],
    missingThread: ["/e.txt", "/a.txt", "/c.txt", "/b.txt", "/f.txt"],
  }),
);
record(
  "class:t1-order",
  same(nativeScenario.t1Paths, ["/e.txt", "/f.txt", "/a.txt", "/c.txt", "/b.txt"]) &&
    same(nativeScenario.t2Folders, ["/d1", "/d2", "/d3"]) &&
    same(nativeScenario.otherAgent, ["/other.txt"]),
);

function runLimits(): Record<string, string[]> {
  const history = new ThreadFileHistory();
  const manyFolders: string[] = [];
  for (let index = 0; index < 55; index += 1) manyFolders.push(`/fold${index}`);
  const manyPaths: string[] = [];
  for (let index = 0; index < 205; index += 1) manyPaths.push(`/file${index}.txt`);
  history.record("agent1", "t1", manyPaths, manyFolders);
  history.record("agent1", "t1", ["/file204.txt", "/new.txt"], ["/fold54"]);
  return {
    paths: [...history.paths("agent1", "t1")],
    folders: [...history.folders("agent1", "t1")],
  };
}

const nativeLimits = runLimits();
record(
  "class:limits",
  nativeLimits.paths?.length === 200 &&
    nativeLimits.paths?.[0] === "/file6.txt" &&
    nativeLimits.paths?.at(-1) === "/new.txt" &&
    nativeLimits.folders?.length === 50 &&
    nativeLimits.folders?.[0] === "/fold5",
);

const appendDirect = appendPaths(["/a.txt"], ["/b.txt", "/a.txt", "rel.txt", null], 200);
record(
  "append:direct",
  same(appendDirect, { paths: ["/b.txt", "/a.txt"], recorded: true }),
);
const appendOverLimit = appendPaths(["/a", "/b", "/c"], ["/d"], 2);
record(
  "append:over-limit-single-shift",
  same(appendOverLimit, { paths: ["/b", "/c", "/d"], recorded: true }),
);
record(
  "append:accents",
  same(appendPaths(["/año"], ["/canción 👍", "/año"], 200), { paths: ["/canción 👍", "/año"], recorded: true }),
);
record("append:empty-candidates", same(appendPaths(["/a"], [], 200), { paths: ["/a"], recorded: false }));

const entriesInput = [
  { id: "t1", agentId: "a1", paths: ["/1"], folders: ["/f1"] },
  { id: "t2", agentId: "a1", paths: ["/2"], folders: ["/f2"] },
  { id: "t3", agentId: "a2", paths: ["/3"], folders: ["/f3"] },
];
const entriesPreferred = threadEntries("a1", "t1", "paths", entriesInput);
record("entries:preferred-last", same(entriesPreferred, ["/2", "/1"]));
const entriesNull = threadEntries("a1", null, "paths", entriesInput);
record("entries:null-thread", same(entriesNull, ["/1", "/2"]));
const entriesOtherAgent = threadEntries("a1", "t3", "paths", entriesInput);
record("entries:other-agent-preferred", same(entriesOtherAgent, ["/1", "/2"]));
const entriesFolders = threadEntries("a1", "t2", "folders", entriesInput);
record("entries:folders-kind", same(entriesFolders, ["/f1", "/f2"]));
const entriesEmptyThread = threadEntries("a1", "", "paths", entriesInput);
record("entries:empty-thread", same(entriesEmptyThread, ["/1", "/2"]));

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`);
if (report.failed > 0) {
  throw new Error(`${report.failed} thread file history case(s) differ. See ${join(outDir, "report.json")}`);
}
