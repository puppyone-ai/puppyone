import { raw, stream } from '../bindings/api';

export function observeWorkspace(project: string, generation: string, signal: AbortSignal) {
  return stream(['workspace.events', project], { signal }, new URLSearchParams({ generation }).toString());
}

export function resumeWorkspace(project: string) {
  return raw(['computers.open', project], { timeoutMs: 180000 });
}
