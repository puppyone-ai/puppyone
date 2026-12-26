import { execute, readyPlan, type Operation, type Plan } from './operations';
import { apiBlob, publicJson, submitDeviceProof, signedApiResource, apiRequest, apiRawRequest, apiStreamRequest, type ApiRequestOptions } from '@/client/browser/http';

type Options = Pick<ApiRequestOptions, 'signal' | 'body' | 'headers' | 'timeoutMs' | 'cache' | 'keepalive'>;

function request(plan: Plan, options?: Options): ApiRequestOptions {
  if (plan.transport !== 'api' && plan.transport !== 'shared') throw new Error('invalid_transport');
  const { signal, body, headers, timeoutMs, cache, keepalive } = options ?? {};
  signal?.throwIfAborted();
  if (plan.method === 'GET' && body != null) throw new Error('invalid_body');
  return {
    ...(plan.method === 'GET' ? {} : { method: plan.method }),
    ...(body != null && { body }), ...(signal && { signal }), ...(headers && { headers }),
    ...(timeoutMs != null && { timeoutMs }), ...(cache && { cache }),
    ...(keepalive != null && { keepalive }),
    ...(plan.retry && { replaySession: true }),
  };
}

/** Authenticated API envelope. The route, target and retry policy come from Rust. */
export function json<T>(action: Operation, options?: Options, query = '') {
  return execute(action, query, plan => apiRequest<T>(plan.endpoint, request(plan, options)));
}

export function raw<T>(action: Operation, options?: Options, query = '') {
  return execute(action, query, plan => apiRawRequest<T>(plan.endpoint, request(plan, options)));
}

export function stream(action: Operation, options?: Options, query = '') {
  return execute(action, query, plan => {
    if (plan.method !== 'GET') throw new Error('invalid_stream');
    return apiStreamRequest(plan.endpoint, request(plan, options));
  });
}

export function publishedBytes(project: string, query: URLSearchParams, signal?: AbortSignal) {
  return execute(['published.raw', project], query.toString(), plan => {
    if (plan.transport !== 'bytes' || plan.method !== 'GET') throw new Error('invalid_transport');
    return apiBlob(plan.endpoint, { signal, cache: 'no-store', replaySession: plan.retry });
  });
}

/** The signed URL can only address the resource whose ticket was requested.
 * No bearer token is ever placed in a URL or forwarded to a media element. */
export function signedResource(project: string, mode: 'inline' | 'download', url: string) {
  const action = mode === 'inline' ? 'published.signInline' : 'published.signDownload';
  const issuer = readyPlan([action, project], 'api');
  return signedApiResource(issuer.endpoint.replace(/\/sign$/, ''), url);
}

export function publicData<T>(operation: ['oauth.finish', string] | ['deployment.read'], body?: unknown) {
  return execute(operation, '', (plan, login) => {
    if (plan.transport !== 'public' && plan.transport !== 'local') throw new Error('invalid_transport');
    return publicJson<T>(plan, login, body);
  });
}

export function deviceProof<T>(
  operation: ['computers.enroll'] | ['computers.certificate', string],
  owner: string, request: { body: object; signal: AbortSignal; proof?: Record<string, string> },
) {
  return execute(operation, '', (plan, login) => {
    if (plan.transport !== 'proof' || plan.access !== 'cloud' || plan.method !== 'POST') {
      throw new Error('invalid_transport');
    }
    return submitDeviceProof<T>(plan.endpoint, owner, login, request);
  });
}
