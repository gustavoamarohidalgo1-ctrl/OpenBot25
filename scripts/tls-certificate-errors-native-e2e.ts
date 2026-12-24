import { nativeInlineAdapter } from "../src/backend/native-request";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isCertificateNameMismatchCode, isUntrustedCertificateCode } from "../src/backend/tls-certificate-errors";

const { isUntrustedCertificateCodeNative, isCertificateNameMismatchCodeNative } = nativeInlineAdapter("tls-certificate-errors", "openbot_native_tls_certificate_errors_v1").required;

const outDir = join(import.meta.dir, "..", ".openbot-build", "tls-certificate-errors-native-e2e");
mkdirSync(outDir, { recursive: true });

interface CaseResult {
  readonly name: string;
  readonly pass: boolean;
  readonly nativeUsed: boolean;
}

interface Case {
  readonly name: string;
  readonly code: string;
  readonly untrusted: boolean;
  readonly mismatch: boolean;
}

const cases: Case[] = [
  { name: "self-signed-chain", code: "SELF_SIGNED_CERT_IN_CHAIN", untrusted: true, mismatch: false },
  { name: "depth-zero", code: "DEPTH_ZERO_SELF_SIGNED_CERT", untrusted: true, mismatch: false },
  { name: "issuer", code: "UNABLE_TO_GET_ISSUER_CERT", untrusted: true, mismatch: false },
  { name: "issuer-locally", code: "UNABLE_TO_GET_ISSUER_CERT_LOCALLY", untrusted: true, mismatch: false },
  { name: "leaf-signature", code: "UNABLE_TO_VERIFY_LEAF_SIGNATURE", untrusted: true, mismatch: false },
  { name: "cert-untrusted", code: "CERT_UNTRUSTED", untrusted: true, mismatch: false },
  { name: "authority-invalid", code: "ERR_CERT_AUTHORITY_INVALID", untrusted: true, mismatch: false },
  { name: "altname-invalid", code: "ERR_TLS_CERT_ALTNAME_INVALID", untrusted: false, mismatch: true },
  { name: "common-name-invalid", code: "ERR_CERT_COMMON_NAME_INVALID", untrusted: false, mismatch: true },
  { name: "expired", code: "CERT_EXPIRED", untrusted: false, mismatch: false },
  { name: "lowercase", code: "cert_untrusted", untrusted: false, mismatch: false },
  { name: "empty", code: "", untrusted: false, mismatch: false },
];
const results: CaseResult[] = [];
for (const entry of cases) {
  process.env.OPENBOT_TLS_CERTIFICATE_ERRORS_DISABLED = "1";
  const expectedUntrusted = isUntrustedCertificateCode(entry.code);
  const expectedMismatch = isCertificateNameMismatchCode(entry.code);
  delete process.env.OPENBOT_TLS_CERTIFICATE_ERRORS_DISABLED;
  const nativeUntrusted = isUntrustedCertificateCodeNative(entry.code);
  const nativeMismatch = isCertificateNameMismatchCodeNative(entry.code);
  const wiredUntrusted = isUntrustedCertificateCode(entry.code);
  const wiredMismatch = isCertificateNameMismatchCode(entry.code);
  process.env.OPENBOT_TLS_CERTIFICATE_ERRORS_DISABLED = "1";
  const fallbackUntrusted = isUntrustedCertificateCode(entry.code);
  const fallbackMismatch = isCertificateNameMismatchCode(entry.code);
  delete process.env.OPENBOT_TLS_CERTIFICATE_ERRORS_DISABLED;
  const pass =
    wiredUntrusted === expectedUntrusted &&
    wiredMismatch === expectedMismatch &&
    fallbackUntrusted === expectedUntrusted &&
    fallbackMismatch === expectedMismatch &&
    nativeUntrusted === entry.untrusted &&
    nativeMismatch === entry.mismatch &&
    expectedUntrusted === entry.untrusted &&
    expectedMismatch === entry.mismatch;
  results.push({
    name: entry.name,
    pass,
    nativeUsed: nativeUntrusted !== undefined && nativeMismatch !== undefined,
  });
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
  throw new Error(`${report.failed} tls certificate errors case(s) differ. See ${join(outDir, "report.json")}`);
}
