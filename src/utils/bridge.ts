/** Calls to the Rust side, with a gate for agents and a way to wait until the app is quiet. */
import { invoke as tauriInvoke } from "@tauri-apps/api/core";

/** Returns why a command may not run right now, or null. */
type Gate = (command: string) => string | null;

let gate: Gate = () => null;
let running = 0;
let waiters: (() => void)[] = [];
let failures: string[] = [];

export function setGate(next: Gate) {
  gate = next;
}

/** `mayFail`: failing is a normal answer here, not something to report to an agent. */
export async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
  { mayFail = false } = {}
): Promise<T> {
  const refusal = gate(command);
  if (refusal) {
    failures.push(refusal);
    throw refusal;
  }
  running += 1;
  try {
    return await tauriInvoke<T>(command, args);
  } catch (err) {
    if (!mayFail) failures.push(String(err));
    throw err;
  } finally {
    running -= 1;
    if (running === 0) waiters.splice(0).forEach((resume) => resume());
  }
}

/** One turn of the event loop. Not a timer: WebKit slows those down in a covered window. */
const nextTurn = () =>
  new Promise<void>((resolve) => {
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => {
      port1.close();
      resolve();
    };
    port2.postMessage(null);
  });

/** Run `action`, wait for the calls it leads to, and return the errors they ended with. */
export async function runToQuiet(action: () => unknown): Promise<string[]> {
  failures = [];
  await action();
  for (let quiet = 0; quiet < 3; quiet += 1) {
    await nextTurn();
    if (running === 0) continue;
    await new Promise<void>((resolve) => waiters.push(resolve));
    quiet = -1;
  }
  return failures;
}
