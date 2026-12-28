import { NextResponse, type NextRequest } from 'next/server';
import { getServerApiBaseUrl } from './server-env';

const route = /^\/api\/host-socket\/(tunnel|screen)\/([a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})$/;
const proofPattern = /^po\.([a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})\.(\d{10})\.([A-Za-z0-9_-]{86})$/;

// Browser WebSockets cannot set the three native proof headers. Translate the
// offer at upgrade time, without putting tokens in URLs or terminating SSH.
export function relayUpgrade(request: NextRequest) {
  const { headers, nextUrl } = request;
  const target = route.exec(nextUrl.pathname);
  const [version, bearer, proof, extra] = (headers.get('sec-websocket-protocol') || '').split(/,\s*/);
  const signed = proofPattern.exec(proof);
  const origin = headers.get('origin');
  if (!target || !signed || extra !== undefined || version !== 'version.v1'
    || !/^version\.bearer\.[\w-]+\.[\w-]+\.[\w-]+$/.test(bearer)
    || request.method !== 'GET' || headers.get('upgrade')?.toLowerCase() !== 'websocket'
    || !origin || !/^https?:\/\//.test(origin) || origin.split('/')[2] !== headers.get('host')
    || nextUrl.search) return new NextResponse(null, { status: 403 });

  const [, kind, id] = target;
  const path = kind === 'tunnel' ? 'folders/' + id + '/tunnel' : 'devices/' + id + '/screen';
  const forwarded = new Headers();
  for (const name of ['host', 'upgrade', 'connection', 'sec-websocket-key', 'sec-websocket-version']) {
    const value = headers.get(name);
    if (value) forwarded.set(name, value);
  }
  forwarded.set('sec-websocket-protocol', [version, bearer].join(', '));
  forwarded.set('x-puppyone-device-id', 'client:' + signed[1]);
  forwarded.set('x-puppyone-device-timestamp', signed[2]);
  forwarded.set('x-puppyone-device-signature', signed[3].replaceAll('-', '+').replaceAll('_', '/') + '==');
  return NextResponse.rewrite(new URL('/api/v1/hosts/' + path, getServerApiBaseUrl()), {
    request: { headers: forwarded },
  });
}
