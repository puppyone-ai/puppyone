import { accessToken } from './credentials';
import { createRequestScope, withAbort } from '@/lib/requestScope';

interface Request {
  endpoint: string;
  method: string;
}

export interface TransferOptions {
  signal?: AbortSignal;
  body?: Record<string, unknown> | FormData;
}

/** Same-origin streaming proxy. Keep cancellation active through body decoding.
 * Multipart retries belong to the upload, not to a general request wrapper. */
export async function sendTransfer<T>(
  { method, endpoint }: Request, login: AbortSignal, { body, signal }: TransferOptions, ignoreBody: boolean,
) {
  const scope = createRequestScope(signal, 290_000, login);
  try {
    scope.signal.throwIfAborted();
    const token = await withAbort(accessToken(), scope.signal);
    if (!token) throw new Error('Not authenticated');
    const form = body instanceof FormData;
    const response = await withAbort(fetch(endpoint, {
      method, signal: scope.signal, redirect: 'error', cache: 'no-store',
      headers: {
        Authorization: `Bearer ${token}`,
        ...(body && !form && { 'Content-Type': 'application/json' }),
      },
      body: !body || form ? body : JSON.stringify(body),
    }), scope.signal);
    if (!response.ok) {
      const detail = await withAbort(response.text(), scope.signal);
      throw Object.assign(new Error(`Transfer failed (${response.status}): ${detail.slice(0, 400)}`), { status: response.status });
    }
    if (response.status === 204 || ignoreBody) {
      await response.body?.cancel();
      return undefined as T;
    }
    return await withAbort(response.json(), scope.signal) as T;
  } finally {
    scope.dispose();
  }
}

interface Part {
  blob: Blob;
  progress: (bytes: number) => void;
  signal: AbortSignal;
}

/** XHR is needed for actual browser upload progress. The application owns
 * backoff and the file/part association. No UI supplies an address or token. */
export async function putPart({ endpoint, method }: Request, part: Part, login: AbortSignal) {
  const scope = createRequestScope(part.signal, 290_000, login);
  try {
    scope.signal.throwIfAborted();
    const token = await withAbort(accessToken(), scope.signal);
    if (!token) throw Object.assign(new Error('Not authenticated'), { nonRetryable: true });
    scope.signal.throwIfAborted();
    return await new Promise<string>((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      const cancel = () => {
        xhr.abort();
        reject(scope.signal.reason);
      };
      xhr.open(method, endpoint, true);
      xhr.setRequestHeader('Authorization', `Bearer ${token}`);
      xhr.setRequestHeader('Content-Type', 'application/octet-stream');
      xhr.upload.onprogress = event => {
        if (event.lengthComputable && !scope.signal.aborted) part.progress(event.loaded);
      };
      xhr.onload = () => {
        if (xhr.status < 200 || xhr.status >= 300) {
          const nonRetryable = xhr.status >= 400 && xhr.status < 500 && xhr.status !== 408 && xhr.status !== 429;
          reject(Object.assign(new Error(`Part upload failed (${xhr.status})`), { nonRetryable }));
          return;
        }
        try {
          const etag: unknown = JSON.parse(xhr.responseText)?.etag;
          if (typeof etag !== 'string' || !etag) throw new Error('Part response missing etag');
          resolve(etag);
        } catch (error) { reject(error); }
      };
      xhr.onerror = () => reject(new Error('Part upload failed at network layer'));
      xhr.onabort = () => reject(scope.signal.reason ?? new DOMException('Aborted', 'AbortError'));
      scope.signal.addEventListener('abort', cancel, { once: true });
      xhr.send(part.blob);
    });
  } finally {
    scope.dispose();
  }
}
