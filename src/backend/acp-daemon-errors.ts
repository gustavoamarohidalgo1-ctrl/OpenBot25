import { RequestError } from "@agentclientprotocol/sdk";
import { type DynamicRecord, isDynamicRecord, isNumber, isString } from "@openbot/contracts/runtime-values";
import {
  AgentProcessExitError,
  ProviderModelNotOfferedError,
  ProviderSessionBusyError,
  ProviderSettingsConflictError,
  ProviderTurnActiveError,
} from "./agent-client";
import { ProviderClientOperationError, ProviderSignInError } from "./provider-client-effects";
import { TimeoutError } from "./with-timeout";

const HELD_ERRORS = 200;

class NamedAcpError extends Error {
  constructor(name: string, message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = name;
  }
}

function faultKind(error: unknown): string {
  if (error instanceof RequestError) return "rpc";
  if (error instanceof TimeoutError) return "timeout";
  if (error instanceof ProviderSignInError) return "signIn";
  if (error instanceof NamedAcpError && error.name === "MissingAcpSessionError") return "missingSession";
  return error instanceof Error ? "error" : "text";
}

export class AcpDaemonErrors {
  readonly #held = new Map<number, unknown>();
  #next = 0;

  constructor(
    private readonly label: string,
    private readonly redact: (text: string) => string,
  ) {}

  describe(failure: unknown): DynamicRecord {
    const error = failure instanceof ProviderClientOperationError ? failure.cause : failure;
    this.#next += 1;
    this.#held.set(this.#next, error);
    this.#held.delete(this.#next - HELD_ERRORS);
    const request = error instanceof RequestError ? error : null;
    return {
      kind: faultKind(error),
      message: error instanceof Error ? error.message : String(error),
      code: request?.code ?? null,
      hasData: request?.data !== undefined,
      data: request?.data ?? null,
      held: this.#next,
    };
  }

  original(fault: unknown): unknown {
    return this.#rebuild(fault, (text) => text);
  }

  shown(fault: unknown): Error {
    const error = this.#rebuild(fault, this.redact);
    return error instanceof Error ? error : new Error(String(error));
  }

  #rebuild(fault: unknown, shown: (text: string) => string): unknown {
    if (!isDynamicRecord(fault)) return new Error(shown(String(fault)));
    const facts = isDynamicRecord(fault.data) ? fault.data : {};
    if (isNumber(facts.held) && this.#held.has(facts.held)) return this.#held.get(facts.held);
    const message = shown(String(fault.message ?? ""));
    const extra = isDynamicRecord(facts.extra) ? facts.extra : {};
    const cause = isDynamicRecord(extra.cause) ? { cause: this.#rebuild(extra.cause, shown) } : undefined;
    switch (fault.kind) {
      case "text":
        return message;
      case "rpc":
        return new RequestError(
          isNumber(fault.code) ? fault.code : -32603,
          message,
          facts.hasData === true ? facts.data : undefined,
        );
      case "timeout":
        return new TimeoutError(message);
      case "signIn":
        return new ProviderSignInError({ message });
      case "missingSession":
        return new NamedAcpError("MissingAcpSessionError", message, cause);
      case "modelsNotLoaded":
        return new NamedAcpError("SessionModelsNotLoadedError", message);
      case "sessionBusy":
        return new ProviderSessionBusyError(this.label);
      case "turnActive":
        return new ProviderTurnActiveError(this.label);
      case "settingsConflict":
        return new ProviderSettingsConflictError(this.label);
      case "modelNotOffered":
        return new ProviderModelNotOfferedError(this.label, String(extra.model));
      case "processExit":
        return new AgentProcessExitError(message, isString(extra.detail) ? shown(extra.detail) : null, cause);
      default:
        return isString(extra.code)
          ? Object.assign(new Error(message, cause), { code: extra.code })
          : new Error(message, cause);
    }
  }
}
