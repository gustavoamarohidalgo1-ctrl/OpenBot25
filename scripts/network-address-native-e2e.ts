import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isPublicAddress } from "../src/backend/network-address";

const outDir = join(import.meta.dir, "..", ".openbot-build", "network-address-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
}

interface Case {
  readonly name: string;
  readonly address: string;
  readonly expected: boolean | "refused";
}

const cases: Case[] = [
  { name: "v4-public", address: "8.8.8.8", expected: true },
  { name: "v4-zero", address: "0.0.0.0", expected: false },
  { name: "v4-private-10", address: "10.0.0.1", expected: false },
  { name: "v4-loopback", address: "127.0.0.1", expected: false },
  { name: "v4-cgnat-low-edge", address: "100.63.0.1", expected: true },
  { name: "v4-cgnat-first", address: "100.64.0.1", expected: false },
  { name: "v4-cgnat-last", address: "100.127.0.1", expected: false },
  { name: "v4-cgnat-high-edge", address: "100.128.0.1", expected: true },
  { name: "v4-link-local", address: "169.254.1.1", expected: false },
  { name: "v4-172-below", address: "172.15.0.1", expected: true },
  { name: "v4-172-first", address: "172.16.0.1", expected: false },
  { name: "v4-172-last", address: "172.31.0.1", expected: false },
  { name: "v4-172-above", address: "172.32.0.1", expected: true },
  { name: "v4-private-192", address: "192.168.1.1", expected: false },
  { name: "v4-multicast", address: "224.0.0.1", expected: false },
  { name: "v4-broadcast", address: "255.255.255.255", expected: false },
  { name: "v4-just-below-multicast", address: "223.255.255.1", expected: true },
  { name: "v6-loopback", address: "::1", expected: false },
  { name: "v6-unspecified", address: "::", expected: false },
  { name: "v6-link-local", address: "fe80::1", expected: false },
  { name: "v6-link-local-edge", address: "febf::1", expected: false },
  { name: "v6-unique-local-fc", address: "fc00::1", expected: false },
  { name: "v6-unique-local-fd", address: "fd12:3456::1", expected: false },
  { name: "v6-multicast", address: "ff02::1", expected: false },
  { name: "v6-public", address: "2001:4860:4860::8888", expected: true },
  { name: "v6-documentation", address: "2001:DB8::1", expected: true },
  { name: "v6-mapped-public", address: "::ffff:8.8.8.8", expected: true },
  { name: "v6-mapped-private", address: "::ffff:10.0.0.1", expected: false },
  { name: "v6-nat64-public", address: "64:ff9b::8.8.8.8", expected: true },
  { name: "v6-nat64-local", address: "64:ff9b:1::1", expected: false },
  { name: "v6-nat64-nonzero-embedded", address: "64:ff9b::1:808:808", expected: false },
  { name: "v6-6to4-public", address: "2002:808:808::1", expected: true },
  { name: "v6-6to4-private", address: "2002:a00:1::1", expected: false },
  { name: "v6-short-zero", address: "0:0:0:0:0:0:0:1", expected: false },
  { name: "brackets-v6", address: "[::1]", expected: false },
  { name: "brackets-v4", address: "[8.8.8.8]", expected: true },
  { name: "zone-gated", address: "fe80::1%eth0", expected: "refused" },
  { name: "invalid-octet", address: "999.1.1.1", expected: "refused" },
  { name: "leading-zero-v4", address: "01.2.3.4", expected: "refused" },
  { name: "short-v4", address: "1.2.3", expected: "refused" },
  { name: "hostname", address: "example.com", expected: "refused" },
  { name: "empty", address: "", expected: "refused" },
  { name: "non-ascii", address: "café.example", expected: "refused" },
];

const results: CaseResult[] = [];
for (const { name, address, expected } of cases) {
  let answer: boolean | "refused";
  try {
    answer = isPublicAddress(address);
  } catch {
    answer = "refused";
  }
  results.push({ name, pass: answer === expected });
}

const failed = results.filter((entry) => !entry.pass);
const report = {
  total: results.length,
  failed: failed.length,
  cases: results,
};
writeFileSync(join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `${JSON.stringify({ total: report.total, failed: report.failed }, null, 2)}\n`,
);
if (report.failed > 0) {
  throw new Error(`${report.failed} network address case(s) differ. See ${join(outDir, "report.json")}`);
}
