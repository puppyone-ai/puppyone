import { useEffect, useState } from 'react';
import { running, type ToolStep } from './toolSteps';

// Local monotonic clock per turn, matching domain/tool_progress.rs. Only the
// next change gets a timer. No polling, provider timestamps or message writes.
const INTERVAL = 300;
interface Clock {
  steps: ToolStep[];
  since: Map<string, number>;
  counted: Set<string>;
  nextCount: number;
  focus?: string;
  concurrent: number;
  wake?: number;
}
export type Progress = Pick<Clock, 'focus' | 'counted' | 'concurrent'>;

export function observeSteps(steps: ToolStep[], now: number, old?: Clock): Clock {
  const since = new Map<string, number>();
  const completed = new Set<string>();
  let oldest = Infinity, concurrent = 0, id;
  for (const step of steps) {
    if (step.background || step.issue) continue;
    if (step.state === 'completed') completed.add(step.call_id);
    else concurrent++;
    if (!running(step)) continue;
    const start = old?.since.get(step.call_id) ?? now;
    since.set(step.call_id, start);
    if (start < oldest) { oldest = start; id = step.call_id; }
  }
  const due = oldest + INTERVAL;
  const focus = now >= due ? id : undefined;
  let wake = id && !focus ? due : undefined;
  const hold = old && now < old.nextCount && [...old.counted].every(key => completed.has(key));
  if (hold && completed.size !== old.counted.size) wake = Math.min(wake ?? Infinity, old.nextCount);
  return { steps, since, focus, concurrent, wake,
    counted: hold ? old.counted : completed, nextCount: hold ? old.nextCount : now + INTERVAL };
}

export function useToolProgress(steps: ToolStep[], active: boolean): Progress | undefined {
  const [clock, setClock] = useState<Clock>();
  const snapshot = active && steps.length ? steps : undefined;
  if (clock?.steps !== snapshot) setClock(snapshot ? observeSteps(snapshot, performance.now(), clock) : undefined);
  useEffect(() => {
    if (clock?.wake == null) return;
    const timer = window.setTimeout(() => {
      const now = performance.now();
      setClock(current => current === clock ? observeSteps(clock.steps, now, clock) : current);
    }, Math.max(0, Math.ceil(clock.wake - performance.now())));
    return () => window.clearTimeout(timer);
  }, [clock]);
  return clock;
}
