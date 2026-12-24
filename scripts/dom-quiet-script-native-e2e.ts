import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { bridgeValue } from "../src/backend/rust-backend";

const outDir = join(import.meta.dir, "..", ".openbot-build", "dom-quiet-script-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

const results: CaseResult[] = [];
function check(name: string, actual: unknown, expected: unknown): void {
  results.push({ name, pass: isDeepStrictEqual(actual, expected) });
}

const watch = [
  "(() => {",
  "  const key = Symbol.for(\"openbot.domQuietWatch\");",
  "  let watch = globalThis[key];",
  "  if (!watch) {",
  "    const created = { last: performance.now(), observers: [], roots: new Set(), expiry: undefined };",
  "    const discover = () => {",
  "      const pending = [document];",
  "      let scanned = 0;",
  "      while (pending.length && scanned < 10000) {",
  "        const root = pending.shift();",
  "        if (!root) continue;",
  "        if (!created.roots.has(root)) {",
  "          const observer = new MutationObserver(changed);",
  "          observer.observe(root, { subtree: true, childList: true, attributes: true, characterData: true });",
  "          created.roots.add(root);",
  "          created.observers.push(observer);",
  "          created.last = performance.now();",
  "        }",
  "        const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);",
  "        let node;",
  "        while ((node = walker.nextNode()) && scanned < 10000) {",
  "          scanned++;",
  "          if (node.shadowRoot) pending.push(node.shadowRoot);",
  "          if (node.localName === 'iframe' || node.localName === 'frame') {",
  "            try { if (node.contentDocument) pending.push(node.contentDocument); } catch {}",
  "          }",
  "        }",
  "      }",
  "    };",
  "    const changed = () => {",
  "      created.last = performance.now();",
  "      discover();",
  "    };",
  "    created.stop = () => {",
  "      clearTimeout(created.expiry);",
  "      for (const observer of created.observers) observer.disconnect();",
  "      if (globalThis[key] === created) delete globalThis[key];",
  "    };",
  "    discover();",
  "    globalThis[key] = created;",
  "    watch = created;",
  "  }",
  "  clearTimeout(watch.expiry);",
  "  watch.expiry = setTimeout(watch.stop, 30000);",
  "  if (\"watch\" === 'watch') return true;",
  "  if (\"watch\" === 'fresh') watch.last = performance.now();",
  "  const started = performance.now();",
  "  return new Promise(resolve => {",
  "    let quietTimer;",
  "    let deadlineTimer;",
  "    const done = value => {",
  "      clearTimeout(quietTimer);",
  "      clearTimeout(deadlineTimer);",
  "      watch.stop();",
  "      resolve(value);",
  "    };",
  "    const check = () => {",
  "      const now = performance.now();",
  "      const left = Math.max(150 - (now - watch.last), 0 - (now - started));",
  "      if (left <= 0) done(true);",
  "      else quietTimer = setTimeout(check, Math.ceil(left));",
  "    };",
  "    deadlineTimer = setTimeout(() => done(false), 5000);",
  "    check();",
  "  });",
  "})()",
].join("\n");

check(
  "dom-quiet-watch",
  bridgeValue({ op: "browserCdpFlow.domQuietScript", mode: "watch", deadlineMs: 5000, floorMs: 0 }),
  watch,
);

const failed = results.filter((entry) => !entry.pass);
const report = { total: results.length, failed: failed.length, results };
writeFileSync(join(outDir, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ total: report.total, failed: report.failed })}\n`);
if (failed.length > 0) {
  throw new Error(`${failed.length} case(s) differ. See ${join(outDir, "report.json")}`);
}
