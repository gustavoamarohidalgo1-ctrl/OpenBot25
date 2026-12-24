import { type ChildProcess, spawn } from "node:child_process";
import { isDynamicRecord, isNumber } from "@openbot/contracts/runtime-values";
import { closeDaemonProcess } from "./provider-daemon";
import { endAbandonedProcesses } from "./provider-process-end";
import { registerProviderProcess } from "./provider-processes";

export class ProviderDaemonProcess {
  readonly child: ChildProcess;
  #providerId: number | null = null;

  constructor(program: string, provider: string) {
    this.child = spawn(program, { stdio: ["pipe", "pipe", "pipe"], windowsHide: true });
    registerProviderProcess(this.child, provider);
  }

  noteProvider(started: unknown): void {
    if (isDynamicRecord(started) && isNumber(started.processId)) this.#providerId = started.processId;
  }

  endAbandonedProvider(): void {
    if (this.#providerId !== null) endAbandonedProcesses(this.#providerId);
    this.#providerId = null;
  }

  async close(stopped: Promise<unknown>, limitMs: number): Promise<void> {
    const deadline = setTimeout(() => this.child.kill("SIGKILL"), limitMs);
    await stopped.catch(() => undefined);
    clearTimeout(deadline);
    if (this.child.exitCode === null && this.child.signalCode === null) this.#providerId = null;
    closeDaemonProcess(this.child);
  }
}
