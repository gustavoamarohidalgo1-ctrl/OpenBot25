import { nativeInlineAdapter } from "./native-request";

export const {
  isUntrustedCertificateCodeNative: isUntrustedCertificateCode,
  isCertificateNameMismatchCodeNative: isCertificateNameMismatchCode,
} = nativeInlineAdapter("tls-certificate-errors", "openbot_native_tls_certificate_errors_v1").required;
