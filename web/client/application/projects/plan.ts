import { checkOwner, currentLogin } from '../../bindings/loginLease';
import { loadClient } from '../../bindings/runtime';
import { raw } from '../../cloud_access/api';

export interface WorkspacePlan {
  plan: 'free' | 'pro' | 'team';
  paymentFailed: boolean;
  hours: { remaining: number; total: number; reset: string | null } | null;
  offer: { cents: number; currency: string; hours: number } | null;
}

/** The browser may read owner facts. Only the desktop checkout changes a plan. */
export async function readWorkspacePlan(user: string, org: string, signal: AbortSignal): Promise<WorkspacePlan | null> {
  const login = currentLogin();
  const options = { signal, cache: 'no-store', timeoutMs: 10000 } as const;
  function checkScope() {
    signal.throwIfAborted();
    login.throwIfAborted();
    checkOwner(user);
  }
  checkScope();
  const client = await loadClient();
  checkScope();
  const access = await raw(['organizations.access', org], options);
  checkScope();
  if (!client.billing_owner(user, org, JSON.stringify(access))) return null;

  // A catalog outage hides the upgrade offer without inventing a price or
  // losing the workspace's authoritative balance.
  const [summary, usage, catalog] = await Promise.all([
    raw(['billing.summary', org], options),
    raw(['billing.usage', org], options).catch(() => null),
    raw(['billing.catalog'], options).catch(() => null),
  ]);
  checkScope();
  const value = client.billing_overview(org, JSON.stringify(summary), JSON.stringify(usage), JSON.stringify(catalog));
  if (!value) throw new Error('plan_unavailable');
  return JSON.parse(value);
}
