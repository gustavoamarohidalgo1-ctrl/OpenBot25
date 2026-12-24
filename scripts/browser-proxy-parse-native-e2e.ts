import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDynamicRecord } from "@openbot/contracts/runtime-values";
import { nativeInlineAdapter } from "../src/backend/native-request";

const socksAddressNative = (host: string) => {
  const parsed = browserProxyParseOps.socksAddress(host);
  return parsed === undefined ? undefined : JSON.parse(parsed).bytes;
};

const browserProxyParseOps = nativeInlineAdapter("browser-proxy-parse","openbot_native_browser_proxy_parse_v1").api;

const outDir = join(import.meta.dir, "..", ".openbot-build", "browser-proxy-parse-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

function parseNative(text: string | undefined): object | string | undefined {
  return text === undefined ? undefined : JSON.parse(text);
}
const HOP = ["proxy-authorization", "proxy-connection", "connection", "keep-alive"];
const results: CaseResult[] = [];
function check(name: string, pass: boolean, native: unknown): void {
  results.push({ name, pass, nativeUsed: native !== undefined });
}
const connect = parseNative(
  browserProxyParseOps.parseRequestNative(
    "CONNECT example.com:443 HTTP/1.1\r\nProxy-Authorization: Basic abc",
    "Basic abc",
    HOP,
  ),
);
check(
  "connect",
  isDynamicRecord(connect) && connect.kind === "connect" && connect.host === "example.com" && connect.port === 443,
  connect,
);
const signIn = parseNative(
  browserProxyParseOps.parseRequestNative(
    "CONNECT example.com:443 HTTP/1.1\r\nProxy-Authorization: Basic nope",
    "Basic abc",
    HOP,
  ),
);
check("sign-in", isDynamicRecord(signIn) && signIn.kind === "signIn", signIn);
const http = parseNative(
  browserProxyParseOps.parseRequestNative(
    "GET http://example.com/a/../b?x=1 HTTP/1.1\r\nProxy-Authorization: Basic abc\r\nHost: example.com\r\nConnection: keep-alive",
    "Basic abc",
    HOP,
  ),
);
check(
  "http",
  isDynamicRecord(http) &&
    http.kind === "http" &&
    http.host === "example.com" &&
    http.port === 80 &&
    http.head === "GET /b?x=1 HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n",
  http,
);
const badVersion = parseNative(
  browserProxyParseOps.parseRequestNative("GET http://example.com/ HTTP/2\r\n\r\n", "Basic abc", HOP),
);
check("bad-version", isDynamicRecord(badVersion) && badVersion.kind === "null", badVersion);
const nameBytes = socksAddressNative("example.com");
check(
  "socks-name",
  Array.isArray(nameBytes) && nameBytes.join(",") === "3,11,101,120,97,109,112,108,101,46,99,111,109",
  nameBytes,
);
const ipv4Bytes = socksAddressNative("1.2.3.4");
const unicodeBytes = socksAddressNative("café.test");
const unicodeName = Buffer.from("café.test");
check(
  "socks-utf8-name",
  Array.isArray(unicodeBytes) && Buffer.from(unicodeBytes).equals(Buffer.from([3, unicodeName.length, ...unicodeName])),
  unicodeBytes,
);
check("socks-ipv4", Array.isArray(ipv4Bytes) && ipv4Bytes.join(",") === "1,1,2,3,4", ipv4Bytes);
const ipv6Bytes = socksAddressNative("::1");
check(
  "socks-ipv6",
  Array.isArray(ipv6Bytes) && ipv6Bytes.length === 17 && ipv6Bytes[0] === 4 && ipv6Bytes[16] === 1,
  ipv6Bytes,
);
check("socks-empty", socksAddressNative("") === null, socksAddressNative(""));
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
  throw new Error(`${report.failed} browser proxy parse case(s) differ. See ${join(outDir, "report.json")}`);
}
