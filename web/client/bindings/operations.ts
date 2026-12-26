import type { Operation } from '@/packages/client-wasm/operations';
import { currentLogin } from '../application/login';
import { type Client, loadedClient, loadClient } from './runtime';

export type { Operation };
export interface Plan {
  readonly access: 'cloud' | 'server';
  readonly transport: 'api' | 'shared' | 'bytes' | 'bff' | 'proof' | 'socket' | 'relay'
    | 'sdk' | 'public' | 'local' | 'login';
  readonly method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE' | 'WS' | 'SDK';
  readonly endpoint: string;
  readonly retry: boolean;
}

function prepare(client: Client, [name, ...parameters]: Operation, query: string) {
  const result: Plan = JSON.parse(client.plan_operation(name, JSON.stringify(parameters), query));
  return Object.freeze(result);
}

// A synchronous adapter (e.g. a socket opened with a ticket) must already
// have passed an asynchronous admission. Never fall back to a JS route.
export function readyPlan(operation: Operation, transport: Plan['transport']): Plan {
  const client = loadedClient();
  if (!client) throw new Error('client_unavailable');
  const plan = prepare(client, operation, '');
  if (plan.transport !== transport) throw new Error('invalid_transport');
  return plan;
}

export async function execute<T>(
  action: Operation, query: string, adapter: (plan: Plan, login: AbortSignal) => Promise<T>,
) {
  const login = currentLogin();
  const client = loadedClient() ?? await loadClient();
  login.throwIfAborted();
  return adapter(prepare(client, action, query), login);
}
