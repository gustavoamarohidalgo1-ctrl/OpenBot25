import { Effect } from "effect";

import { endProcessGroup } from "./provider-process-group";
import { endWindowsProcessTree } from "./windows-process-tree";

export function endAbandonedProcesses(pid: number): void {
  if (process.platform === "win32") {
    void Effect.runPromise(endWindowsProcessTree(pid).pipe(Effect.ignore));
    return;
  }
  endProcessGroup(pid);
}
