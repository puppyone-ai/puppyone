/**
 * Compatibility helpers for cloud CLI sessions on the cloud computer's Server (step 17c).
 *
 * Cloud CLI turns now run through the same owner-only Server HTTP/SSE proxy
 * (`/api/v1/projects/{project_id}/host/*`) as built-in Agent turns.
 */
import type { AgentSession } from '@/client/application/agent/types';
import type { AgentChatSummary } from '../byo/byoRecord';

export function byoSummaryToSession(summary: AgentChatSummary, ownerUserId: string | null): AgentSession {
  return {
    id: summary.sessionId,
    agent_id: summary.cli,
    provider_id: summary.cli,
    title: summary.title || null,
    mode: 'byo',
    visibility: 'private',
    owner_user_id: ownerUserId,
    created_at: summary.createdAt || new Date(summary.updatedAtMs || Date.now()).toISOString(),
    updated_at: summary.updatedAt || new Date(summary.updatedAtMs || Date.now()).toISOString(),
  };
}
