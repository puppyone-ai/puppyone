import type { Session } from '@supabase/supabase-js';
import { loginDestination } from '@/client/application/account/destination';

/** Next's OAuth callback runs on the server with a freshly exchanged session. */
export function completeWebLogin(session: Session, next: string | null, apiUrl: string) {
  return loginDestination(next, () => fetch(`${apiUrl}/auth/initialize`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${session.access_token}` },
    cache: 'no-store', redirect: 'error', signal: AbortSignal.timeout(30_000),
  }));
}
