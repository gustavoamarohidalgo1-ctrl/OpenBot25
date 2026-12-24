import type { FramePacer } from "./browser-screencast-pacing-types";
import { nativeAdapter } from "./native-request";

const { framePacerOfferNative } = nativeAdapter("browser-screencast-pacing").required;
const MINIMUM_FRAME_INTERVAL_MS = 33;

export function createFramePacer<T>(
  emit: (frame: T) => void,
  minimumIntervalMs = MINIMUM_FRAME_INTERVAL_MS,
): FramePacer<T> {
  let lastEmittedAt: number | undefined;
  let held: T | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const send = (frame: T) => {
    lastEmittedAt = Date.now();
    emit(frame);
  };
  const release = () => {
    const frame = held;
    timer = undefined;
    held = undefined;
    if (frame !== undefined) send(frame);
  };
  return {
    offer(frame) {
      const decision = framePacerOfferNative({
        nowMs: Date.now(),
        hasLast: lastEmittedAt !== undefined,
        lastEmittedAt: lastEmittedAt ?? 0,
        hasTimer: timer !== undefined,
        minimumIntervalMs,
      });
      if (decision.kind === "emit") return send(frame);
      held = frame;
      timer ??= setTimeout(release, decision.delayMs);
    },
    stop() {
      clearTimeout(timer);
      timer = undefined;
      held = undefined;
    },
  };
}
