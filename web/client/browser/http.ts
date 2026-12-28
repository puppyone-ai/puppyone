import { accessToken, refreshToken, expireLogin } from './credentials';
import { currentLogin, checkOwner } from '../bindings/loginLease';
import { createRequestScope, withAbort } from '@/lib/requestScope';
import { API_BASE_URL } from '@/client/bindings/environment';
import { scopedResponseBody } from '@/lib/responseStream';
import {
  REPOSITORY_TARGET_CONTRACT_HEADER,
  REPOSITORY_TARGET_CONTRACT_VERSION,
} from '@puppyone/cloud-core';

/**
 * Shared API client.
 * Automatically attaches Authorization header.
 */

const DEFAULT_API_TIMEOUT_MS = 30_000;
const BROWSER_API_PROXY_PREFIX = '/api/backend';

export interface ApiRequestOptions extends RequestInit {
  timeoutMs?: number;
  replaySession?: boolean;
}

function normalizeRelativeApiEndpoint(endpoint: string): string {
  const queryStart = endpoint.indexOf('?');
  const rawPath = queryStart >= 0 ? endpoint.slice(0, queryStart) : endpoint;
  const query = queryStart >= 0 ? endpoint.slice(queryStart) : '';
  const path = rawPath.startsWith('/') ? rawPath : `/${rawPath}`;
  const collapsedPath = path.replace(/\/{2,}/g, '/');
  const canonicalPath =
    collapsedPath.length > 1 ? collapsedPath.replace(/\/+$/g, '') : collapsedPath;
  return `${canonicalPath}${query}`;
}

export class ApiNetworkError extends Error {
  status = 0;
  code = 'NETWORK_ERROR';
  isNetworkError = true;
  endpoint: string;
  url: string;
  cause: unknown;

  constructor(message: string, context: { endpoint: string; url: string; cause: unknown }) {
    super(message);
    this.name = 'ApiNetworkError';
    this.endpoint = context.endpoint;
    this.url = context.url;
    this.cause = context.cause;
  }
}

export function apiDestination(endpoint: string): string {
  if (!endpoint.startsWith('/api/v1/') || endpoint.includes('#') || endpoint.includes('\\')) {
    throw new Error('invalid_destination');
  }
  const path = normalizeRelativeApiEndpoint(endpoint);
  if (typeof window !== 'undefined') {
    return `${BROWSER_API_PROXY_PREFIX}${path}`;
  }
  const base = API_BASE_URL.replace(/\/+$/, '');
  return `${base}${path}`;
}

export function signedApiResource(endpoint: string, address: string) {
  const origin = new URL(API_BASE_URL).origin;
  const resource = new URL(address, origin);
  if (resource.origin !== origin || resource.username || resource.password || resource.hash
      || resource.pathname !== endpoint || !resource.searchParams.get('token')) {
    throw new Error('invalid_signed_resource');
  }
  return apiDestination(endpoint + resource.search);
}

function getNetworkErrorMessage(args: {
  url: string;
  endpoint: string;
  cause: unknown;
  timeoutMs: number;
}): string {
  const { url, endpoint, cause, timeoutMs } = args;
  const isAbort =
    typeof DOMException !== 'undefined' && cause instanceof DOMException
      ? cause.name === 'AbortError'
      : cause instanceof Error && cause.name === 'AbortError';

  const hints: string[] = [];
  try {
    const currentOrigin = typeof window !== 'undefined' ? window.location.origin : '';
    const target = currentOrigin ? new URL(url, currentOrigin) : new URL(url);
    const current = currentOrigin ? new URL(currentOrigin) : null;
    if (target.hostname === 'localhost' || target.hostname === '127.0.0.1') {
      hints.push(`make sure the backend is running at ${target.origin}`);
    }
    if (current && target.origin !== current.origin) {
      hints.push('if the backend is reachable, check CORS, HTTPS, and mixed-content settings');
    }
    if (
      typeof window !== 'undefined' &&
      window.location.hostname !== 'localhost' &&
      target.hostname === 'localhost'
    ) {
      hints.push('remote deployments cannot use localhost as NEXT_PUBLIC_API_URL');
    }
  } catch {
    // ignore malformed URLs; the failed URL is still included below.
  }

  let reason = 'network request failed';
  if (cause instanceof Error && cause.message) reason = cause.message;
  if (isAbort) reason = `request timed out (${Math.round(timeoutMs / 1000)}s)`;
  const hintText = hints.length ? `. ${hints.join('; ')}` : '';
  return `Unable to reach the backend API: ${endpoint} -> ${url} (${reason})${hintText}`;
}

interface ApiResponse<T> {
  code: number;
  message: string;
  data: T;
}

/**
 * Authenticated API request.
 */
export async function apiRequest<T>(endpoint: string, options?: ApiRequestOptions): Promise<T> {
  return requestBody<T>(endpoint, options, 'json');
}

/** JSON endpoints without the Product API's {code, data} envelope. */
export async function apiRawRequest<T>(endpoint: string, options?: ApiRequestOptions): Promise<T> {
  return requestBody<T>(endpoint, options, 'raw');
}

export function apiBlob(endpoint: string, options: ApiRequestOptions) {
  return requestBody<Blob>(endpoint, options, 'bytes');
}

async function requestBody<T>(endpoint: string, options: ApiRequestOptions | undefined, mode: 'json' | 'raw' | 'bytes'): Promise<T> {
  const { timeoutMs = DEFAULT_API_TIMEOUT_MS, ...fetchOptions } = options ?? {};
  const scope = createRequestScope(fetchOptions.signal, timeoutMs, currentLogin());
  try {
    const response = await fetchWithSession(endpoint, { ...fetchOptions, timeoutMs, signal: scope.signal });
    if (mode === 'bytes') return await withAbort(response.blob(), scope.signal) as T;
    return await decode<T>(response, scope.signal, mode);
  } finally {
    scope.dispose();
  }
}

/** Authenticated SSE transport with the same token refresh, proxy and errors as JSON.
 * The request scope remains alive until consumption/cancellation of the body. */
export async function apiStreamRequest(endpoint: string, options: ApiRequestOptions = {}): Promise<Response> {
  const { timeoutMs = 65_000, ...fetchOptions } = options;
  const scope = createRequestScope(fetchOptions.signal, timeoutMs, currentLogin());
  try {
    const response = await fetchWithSession(endpoint, { ...fetchOptions, timeoutMs, signal: scope.signal });
    if (!response.body) { scope.dispose(); return response; }
    return new Response(scopedResponseBody(response.body, scope), {
      status: response.status, headers: response.headers,
    });
  } catch (error) { scope.dispose(); throw error; }
}

function authenticatedHeaders(token: string | null, headers?: HeadersInit) {
  const extras = new Headers(headers);
  for (const key of ['authorization', 'cookie', 'proxy-authorization', REPOSITORY_TARGET_CONTRACT_HEADER]) {
    if (extras.has(key)) throw new Error('reserved_header');
  }
  return {
    'content-type': 'application/json',
    ...Object.fromEntries(extras),
    [REPOSITORY_TARGET_CONTRACT_HEADER]: REPOSITORY_TARGET_CONTRACT_VERSION,
    ...(token && { Authorization: `Bearer ${token}` }),
  };
}

async function fetchWithSession(
  endpoint: string, options: ApiRequestOptions & { signal: AbortSignal }, retry = false,
): Promise<Response> {
  options.signal.throwIfAborted();
  const token = await withAbort(accessToken(), options.signal);
  options.signal.throwIfAborted();
  const { timeoutMs = DEFAULT_API_TIMEOUT_MS, replaySession = false, ...fetchOptions } = options;
  const url = apiDestination(endpoint);

  const headers = authenticatedHeaders(token, fetchOptions.headers);
  let response: Response;
  try {
    response = await withAbort(fetch(url, {
      ...fetchOptions,
      redirect: 'error',
      headers,
      signal: options.signal,
    }), options.signal);
  } catch (cause) {
    if (options.signal.aborted) throw options.signal.reason;
    throw new ApiNetworkError(
      getNetworkErrorMessage({ url, endpoint, cause, timeoutMs }),
      { endpoint, url, cause }
    );
  }

  options.signal.throwIfAborted();
  if (response.status === 401) {
    void response.body?.cancel()?.catch(() => {});
    // Never replay a mutation, even after a successful refresh. An explicit
    // 401 and a network outage have different recovery paths.
    let refreshed: string | null = null;
    if (!retry && typeof window !== 'undefined') {
      refreshed = await withAbort(refreshToken(token), options.signal);
      if (refreshed && replaySession && (fetchOptions.method ?? 'GET') === 'GET') {
        return fetchWithSession(endpoint, options, true);
      }
    }
    if (!refreshed) expireLogin();
    const error: any = new Error('You are not signed in, or your session has expired.');
    error.response = response;
    error.code = 401;
    error.status = 401;
    throw error;
  }

  if (!response.ok) await rejectApiResponse(response, options.signal);

  return response;
}

async function decode<T>(response: Response, signal: AbortSignal, mode: 'json' | 'raw'): Promise<T> {
  if (mode === 'raw' && response.status === 204) return undefined as T;
  const body = await withAbort(response.json(), signal);
  if (mode === 'raw') return body as T;
  const data: ApiResponse<T> = body;

  if (data.code !== 0) {
    const error: any = new Error(data.message || 'API request failed');
    error.response = response;
    error.data = data.data;
    error.code = data.code;
    throw error;
  }

  return data.data;
}

function duplicate(status: number, message: unknown, code: unknown) {
  return status === 409 && (code === 'duplicate_access_point' ||
    (typeof message === 'string' && (message.includes('duplicate_access_point') || message.includes('already exists'))));
}

async function rejectApiResponse(response: Response, signal: AbortSignal): Promise<never> {
  let body: any = null;
  try { body = JSON.parse(await withAbort(response.text(), signal)); } catch (error) {
    if (signal.aborted) throw signal.reason;
  }

  // Puppyone custom format: {"code": N, "message": "...", "data": null}
  // FastAPI standard format: {"detail": "..." | {...}}
  const puppyoneMsg: string | undefined = body?.message;
  const fastApiDetail = body?.detail;

  // Extract the human-readable message
  let errorMsg = `HTTP ${response.status}`;
  if (puppyoneMsg) {
    errorMsg = puppyoneMsg;
  } else if (typeof fastApiDetail === 'string') {
    errorMsg = fastApiDetail;
  } else if (fastApiDetail?.message) {
    errorMsg = fastApiDetail.message;
  }

  const isDuplicate = duplicate(response.status, puppyoneMsg, fastApiDetail?.error);
  // If it's a dup, extract the inner message from Python dict string
  // e.g. "{'error': '...', 'message': 'A sync already exists...'}"
  let cleanMsg = errorMsg;
  if (isDuplicate && typeof puppyoneMsg === 'string') {
    const m = puppyoneMsg.match(/['"]message['"]\s*:\s*['"](.*?)['"]\s*[,}]/s);
    if (m) cleanMsg = m[1];
  }

  const error: any = new Error(cleanMsg);
  error.status = response.status;
  error.code = fastApiDetail?.code ?? body?.code ?? response.status;
  error.detail = fastApiDetail ?? body;
  error.isDuplicate = isDuplicate;
  throw error;
}

/** Deployment metadata and authorization returns never use a bearer token. */
export async function publicJson<T>(
  plan: { method: string; transport: string; endpoint: string },
  login: AbortSignal,
  value?: unknown,
): Promise<T> {
  const url = plan.transport === 'local' ? plan.endpoint : apiDestination(plan.endpoint);
  const scope = createRequestScope(undefined, 30_000, login);
  try {
    scope.signal.throwIfAborted();
    const response = await withAbort(fetch(url, {
      method: plan.method, signal: scope.signal, cache: 'no-store', credentials: 'omit', redirect: 'error',
      ...(value === undefined ? {} : { body: JSON.stringify(value), headers: { 'Content-Type': 'application/json' } }),
    }), scope.signal);
    if (!response.ok) await rejectApiResponse(response, scope.signal);
    return await withAbort(response.json(), scope.signal) as T;
  } finally {
    scope.dispose();
  }
}

/** A rejected device signature is local to this connection. A 401 here must
 * never log out the account or replay an enrollment / certificate issuance. */
export async function submitDeviceProof<T>(endpoint: string, owner: string, login: AbortSignal, request: {
  body: object; signal: AbortSignal; proof?: Record<string, string>;
}) {
  const scope = createRequestScope(request.signal, 15_000, login);
  try {
    scope.signal.throwIfAborted();
    const token = await withAbort(accessToken(), scope.signal);
    scope.signal.throwIfAborted();
    if (!token) throw new Error('auth');
    checkOwner(owner);
    const result = await withAbort(fetch(apiDestination(endpoint), {
      method: 'POST', cache: 'no-store', redirect: 'error', signal: scope.signal,
      headers: authenticatedHeaders(token, request.proof),
      body: JSON.stringify(request.body),
    }), scope.signal);
    if (!result.ok) {
      const failure = await withAbort(result.json().catch(() => null), scope.signal);
      throw new Error(failure?.detail?.code || 'access');
    }
    return await withAbort(result.json(), scope.signal) as T;
  } finally {
    scope.dispose();
  }
}

// Login initialization must use precisely the freshly verified session. The
// ordinary API retry and refresh flow may refer to a different Web account.
export function loginResponse(plan: { endpoint: string; method: string }, login: AbortSignal, token?: string) {
  login.throwIfAborted();
  return fetch(apiDestination(plan.endpoint), {
    method: plan.method, cache: 'no-store', credentials: 'omit', redirect: 'error',
    ...(token && { headers: { Authorization: `Bearer ${token}` } }),
    signal: AbortSignal.any([login, AbortSignal.timeout(token ? 30_000 : 10_000)]),
  });
}
