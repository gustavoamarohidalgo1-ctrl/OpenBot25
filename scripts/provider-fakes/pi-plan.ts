export interface PiStep {
  wait?: number;
  waitFor?: string;
  send?: Record<string, unknown>;
  line?: string;
  stderr?: string;
  answer?: string;
  respond?: Record<string, unknown>;
  fail?: string;
  createSession?: boolean;
  exit?: number;
  kill?: NodeJS.Signals;
  killParent?: NodeJS.Signals;
  tool?: boolean;
}

export interface PiPlan {
  start?: PiStep[];
  on?: { type: string; when?: string; process?: number; times?: number; steps: PiStep[] }[];
  state?: Record<string, unknown>;
  sessionFile?: string;
  noSessionFile?: boolean;
  models?: Record<string, unknown>[];
  messages?: Record<string, unknown>[];
  stats?: Record<string, unknown>;
  updateExit?: number;
  stayAfterInputEnds?: boolean;
}

export const say = (delta: string, contentIndex = 0): PiStep => ({
  send: { type: "message_update", assistantMessageEvent: { type: "text_delta", delta, contentIndex } },
});

export const think = (delta: string, contentIndex = 0): PiStep => ({
  send: { type: "message_update", assistantMessageEvent: { type: "thinking_delta", delta, contentIndex } },
});

export const message = (content: unknown[], stopReason: string, more: Record<string, unknown> = {}): PiStep => ({
  send: { type: "message_end", message: { role: "assistant", content, stopReason, ...more } },
});

export const text = (value: string) => ({ type: "text", text: value });
export const toolCall = (id: string, name: string, args: unknown) => ({ type: "toolCall", id, name, arguments: args });
export const agentStart: PiStep = { send: { type: "agent_start" } };
export const settled: PiStep = { send: { type: "agent_settled" } };
export const accepted: PiStep = { respond: {} };
