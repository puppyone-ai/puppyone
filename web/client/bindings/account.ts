import { readyPlan, type Operation } from './operations';

/** Even synchronous SDK subscriptions use the admitted account operation.
 * No adapter is constructed until Application has loaded the shared client. */
type AccountName = Extract<Operation, [`account.${string}`]>[0];
export function admitAccount(action: Exclude<AccountName, 'account.methods' | 'account.initialize'>) {
  const plan = readyPlan([action], 'sdk');
  if (plan.access !== 'cloud' || plan.method !== 'SDK') throw new Error('invalid_transport');
}
