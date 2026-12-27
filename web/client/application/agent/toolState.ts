import type { AgentTool } from './types';

const states = new Map<string, AgentTool['state']>();
function register(state: AgentTool['state'], ...aliases: string[]) {
  for (const key of [state, ...aliases]) states.set(key, state);
}
register('waiting', 'waiting_approval');
register('blocked', 'waiting-for-user');
register('approved');
register('rejected', 'declined', 'cancelled', 'canceled', 'interrupted');
register('failed', 'error', 'warning');
register('completed', 'succeeded', 'done');
register('pending', 'queued');
register('executing', 'running', 'in-progress');

/** Preserve non-success outcomes across Server snapshots and replay. Only an
 * actual approval request may enable the approval dock. */
export function toolState(raw: string, event = ''): AgentTool['state'] {
  if (event.includes('approval_requested')) return 'waiting';
  if (event.endsWith('.failed')) return 'failed';
  const state = typeof raw === 'string' && states.get(raw.toLowerCase());
  if (state) return state;
  if (event.endsWith('.completed') && !raw) return 'completed';
  return !raw && event ? 'executing' : 'unknown';
}
