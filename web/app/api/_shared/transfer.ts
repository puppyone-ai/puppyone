import { getServerApiBaseUrl } from '@/lib/server-env';
import { createRequestScope } from '@/lib/requestScope';
import { scopedResponseBody } from '@/lib/responseStream';

type Service = 'upload' | 'ingest';

function destination(service: Service, request: Request) {
  const { searchParams } = new URL(request.url);
  // Preserve the original proxy defaults for older clients. Never splice
  // decoded path values or a second destination into the upstream URL.
  const paths = searchParams.getAll('path');
  const path = paths[0] ?? (service === 'upload' ? 'init' : 'submit/file');
  const segments = path.split('/');
  if (paths.length > 1 || segments.some(part => !/^[A-Za-z0-9_&-]+$/.test(part))) return null;
  searchParams.delete('path');
  const base = getServerApiBaseUrl().replace(/\/+$/, '');
  const target = new URL(`${base}/api/v1/${service}/${segments.map(encodeURIComponent).join('/')}`);
  target.search = searchParams.toString();
  return target;
}

function transferHeaders(headers: Headers) {
  const forwarded = new Headers();
  for (const name of ['authorization', 'content-type', 'content-length']) {
    const value = headers.get(name);
    if (value) forwarded.set(name, value);
  }
  return forwarded;
}

/** Keep file uploads streaming, including through the Next server. Forward
 * neither application cookies nor redirects and abort upstream on disconnect. */
export function transferRoute(service: Service) {
  return async (request: Request) => {
    const url = destination(service, request);
    if (!url) return Response.json({ error: 'Invalid transfer path' }, { status: 400 });
    const scope = createRequestScope(request.signal, 285_000);
    try {
      const { method, headers, body } = request;
      const options: RequestInit & { duplex?: 'half' } = {
        method, headers: transferHeaders(headers),
        cache: 'no-store', redirect: 'error', signal: scope.signal,
        ...(body && method !== 'GET' && method !== 'DELETE' && { body, duplex: 'half' }),
      };
      const response = await fetch(url, options);
      if (!response.body) scope.dispose();
      return new Response(response.body ? scopedResponseBody(response.body, scope) : null, {
        status: response.status,
        headers: { 'content-type': response.headers.get('content-type') || 'application/json', 'cache-control': 'no-store' },
      });
    } catch {
      scope.dispose();
      let status = scope.signal.aborted ? 504 : 502;
      if (request.signal.aborted) status = 499;
      return Response.json({ error: 'Transfer unavailable' }, { status });
    }
  };
}
