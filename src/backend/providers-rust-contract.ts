import type { DynamicRecord } from "@openbot/contracts/runtime-values";
import type { AcpMcpServer } from "./mcp-provider-shapes-types";

type Variables = Readonly<Record<string, string>>;

export type SignInRefusal =
  | "unsupported"
  | "needsKey"
  | "needsConnection"
  | "noCodeSignIn"
  | "codeLoginUnsupported";

export interface ProvidersRustContract {
  signInRefusal: {
    input: {
      supported: boolean;
      takesKey: boolean;
      cliFound: boolean;
      codeRequested: boolean;
      codeFlow: "device" | "paste" | "link" | null;
      codePiped: boolean;
      pasteSupported: boolean;
    };
    output: SignInRefusal | null;
  };
  signedInPlan: {
    input: {
      accountType: string;
      keyAccountType: string | null;
      hasOwnKey: boolean;
      afterSignIn: boolean;
      reportsUsage: boolean;
      keyAccount: boolean;
    };
    output: {
      usesApiKey: boolean;
      checksKey: boolean;
      readsUsage: boolean;
    };
  };
  dueAccountChecks: {
    input: {
      nowMs: number;
      accounts: { busy: boolean; checkedAt: number | null }[];
    };
    output: number[];
  };
  piFailureSignals: {
    input: { message: string; ownKey: boolean };
    output: {
      status: number | null;
      stopped: boolean;
      keyText:
        | "error.provider.keyProviderLowCredit"
        | "error.provider.keyProviderNoBalance"
        | "error.provider.keyProviderRefused"
        | null;
      refusedReasonAt: number | null;
    };
  };
  museServers: {
    input: { optional: AcpMcpServer[]; required: AcpMcpServer[] };
    output: Record<string, DynamicRecord>;
  };
  antigravityEnvironment: {
    input: {
      agent: Variables;
      account: Variables;
      savedKey: string | null;
      provider: Variables;
    };
    output: Record<string, string>;
  };
  grokAuthMethod: {
    input: {
      keySet: boolean;
      signedIn: boolean;
      methodIds: string[];
    };
    output: string | null;
  };
}
