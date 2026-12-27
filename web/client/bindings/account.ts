import { readyPlan, type Operation } from './operations';

/** Even synchronous SDK subscriptions use the admitted account operation.
 * No adapter is constructed until Application has loaded the shared client. */
type AccountName = Extract<Operation, [`account.${string}`]>[0];
export function admitAccount(action: Exclude<AccountName, 'account.methods' | 'account.initialize'>) {
  const plan = readyPlan([action], 'sdk');
  if (plan.access !== 'cloud' || plan.method !== 'SDK') throw new Error('invalid_transport');
}

/** A credential-free instruction from Application. Only the adapter sees the SDK session. */
export type DelegatedTarget = {
  kind: 'desktop' | 'website';
  state: string;
  challenge: string;
  callback: () => URL;
  attemptTTL: number;
  expired: string;
};

export type AccountTarget = DelegatedTarget | {
  kind: 'web';
  destination: (initialize: () => Promise<Response>) => Promise<string>;
};

export type InitializeSignIn = (token: string, login: AbortSignal) => Promise<Response>;
