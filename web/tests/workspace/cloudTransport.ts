import { vi } from 'vitest';
import { loadedClient } from '@/client/bindings/runtime';
import type { CloudTransport } from '@puppyone/cloud-core';
import type { Plan } from '@/client/bindings/operations';

/** Retain exact assertions about the HTTP wire, including escaping. Exercise
 * the production WASM planner and only replace the actual network. */
export function transport() {
  const methods = { get: vi.fn(), post: vi.fn(), put: vi.fn(), patch: vi.fn(), del: vi.fn() };
  const request: CloudTransport['request'] = ([name, ...args], { body, query } = {}) => {
    const plan: Plan = JSON.parse(loadedClient()!.plan_operation(name, JSON.stringify(args), query ?? ''));
    if (plan.access !== 'cloud' || plan.transport !== 'shared') throw new Error('Unexpected endpoint');
    const verb = plan.method === 'DELETE' ? 'del' : plan.method.toLowerCase() as keyof typeof methods;
    return body === undefined ? methods[verb](plan.endpoint) : methods[verb](plan.endpoint, body);
  };
  return { ...methods, request };
}
