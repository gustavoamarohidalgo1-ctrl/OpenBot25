import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { Effect } from "effect";
import { whatsAppMentionNumbersNative } from "../src/backend/messaging/whatsapp/whatsapp-native";

const outDir = join(import.meta.dirname, "..", ".openbot-build", "whatsapp-mentions-native-e2e");
mkdirSync(outDir, { recursive: true });

const CASES = [
  { name: "plain", text: "ping @1234567890 now", expected: ["1234567890"] },
  { name: "duplicate", text: "@1234567890 and @1234567890 again", expected: ["1234567890"] },
  { name: "short-number", text: "ping @1234", expected: [] },
  { name: "in-fence", text: "```\nping @1234567890\n```", expected: [] },
  { name: "in-inline-code", text: "use `@1234567890` here", expected: [] },
  { name: "after-word", text: "mail a@1234567890", expected: [] },
  {
    name: "unicode-boundaries",
    text: "é@12345 😀@67890 @34567ñ @34567_ @34567a",
    expected: ["12345", "67890", "34567"],
  },
  { name: "two-numbers", text: "@11111 then @22222", expected: ["11111", "22222"] },
  { name: "none", text: "no mentions here", expected: [] },
];
const cases = await Effect.runPromise(
  Effect.forEach(CASES, ({ name, text, expected }) =>
    whatsAppMentionNumbersNative(text).pipe(
      Effect.map((actual) => ({ name, expected, actual, pass: isDeepStrictEqual(actual, expected) })),
    ),
  ),
);
const failed = cases.filter((entry) => !entry.pass).length;
writeFileSync(join(outDir, "report.json"), JSON.stringify({ total: cases.length, failed, cases }, null, 2));
process.stdout.write(`${JSON.stringify({ total: cases.length, failed })}\n`);
if (failed > 0) process.exitCode = 1;
