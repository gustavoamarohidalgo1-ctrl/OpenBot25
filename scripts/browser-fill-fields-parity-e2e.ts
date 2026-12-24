import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { FILL_FIELD_STATE_FUNCTION } from "../src/backend/browser-fill-fields";
import { nativeAdapter } from "../src/backend/native-request";

const fillFieldStateFunctionNative = nativeAdapter("browser-fill-fields").required.fillFieldStateFunctionNative;

const OUT = resolve(import.meta.dirname, "../.openbot-build/browser-fill-fields-parity-e2e");
const EXPECTED_TEMPLATE = String.raw`function(expected, origin, select, text, requireActive) {
  if (!this.isConnected || this.ownerDocument !== document || window !== window.top || location.origin !== origin) return null;
  if (this.localName !== 'textarea' && (this.localName !== 'input' || !['text', 'search', 'tel', 'url', 'email'].includes(this.type))) return null;
  if (this.isContentEditable || this.readOnly || this.disabled || this.matches(':disabled') || this.getAttribute('aria-disabled') === 'true') return null;
  const autocomplete = (this.getAttribute('autocomplete') || this.form?.getAttribute('autocomplete') || '').toLowerCase().split(/\s+/);
  if (autocomplete.some(value => value.includes('password') || value === 'one-time-code' || value.startsWith('cc-'))) return null;
  if (this.getClientRects().length === 0) return null;
  for (let element = this; element; element = element.parentElement || element.getRootNode()?.host) {
    const style = getComputedStyle(element);
    if (Element.prototype.hasAttribute.call(element, 'hidden') || Element.prototype.hasAttribute.call(element, 'inert') || element.getAttribute('aria-hidden') === 'true' || style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse' || style.contentVisibility === 'hidden' || style.opacity === '0') return null;
  }
  const fingerprint = JSON.stringify([this.localName, this.type || '', this.getAttribute('autocomplete'), this.form?.getAttribute('autocomplete'), this.getAttribute('id'), this.getAttribute('name'), this.getAttribute('aria-label'), this.getAttribute('placeholder'), this.getAttribute('maxlength'), this.getAttribute('pattern')]);
  const state = JSON.stringify([fingerprint, this.value]);
  if (expected !== null && (text === null ? state !== expected : fingerprint !== JSON.parse(expected)[0])) return null;
  if (select || requireActive) {
    let active = document.activeElement;
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    if (active !== this) return null;
    if (select) this.select();
  }
  if (text !== null && this.value !== text) return null;
  return state;
}`;

function libraryFile():
  | "openbot_browser_fill_fields.dll"
  | "libopenbot_browser_fill_fields.dylib"
  | "libopenbot_browser_fill_fields.so" {
  if (process.platform === "win32") return "openbot_browser_fill_fields.dll";
  if (process.platform === "darwin") return "libopenbot_browser_fill_fields.dylib";
  return "libopenbot_browser_fill_fields.so";
}

async function main(): Promise<void> {
  await mkdir(OUT, { recursive: true });
  const configured = process.env.OPENBOT_BROWSER_FILL_FIELDS_PATH;
  const libraryPath = configured ?? resolve(import.meta.dirname, "../native/target/release", libraryFile());
  assert.ok(existsSync(libraryPath), `browser fill fields library not found at ${libraryPath}`);

  const native = fillFieldStateFunctionNative();
  assert.notEqual(native, undefined, "native template engaged");
  assert.equal(native, EXPECTED_TEMPLATE, "native template differs from the fixed template");
  assert.equal(FILL_FIELD_STATE_FUNCTION, EXPECTED_TEMPLATE, "module template differs from the fixed template");

  const results = [{ name: "fill-field-state-function", pass: true }];
  const report = { ok: true, libraryPath, total: results.length, failed: 0, results };
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify({ total: report.total, failed: 0 })}\n`);
}

main().catch(async (cause) => {
  const report = { ok: false, error: cause instanceof Error ? cause.message : String(cause) };
  await mkdir(OUT, { recursive: true }).catch(() => undefined);
  await writeFile(join(OUT, "report.json"), `${JSON.stringify(report, null, 2)}\n`).catch(() => undefined);
  process.stderr.write(`${JSON.stringify(report)}\n`);
  process.exit(1);
});
