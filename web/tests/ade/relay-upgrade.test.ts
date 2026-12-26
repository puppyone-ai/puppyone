// @vitest-environment node
import { NextRequest } from 'next/server';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { relayUpgrade } from '@/lib/relayUpgrade';

const id = '00000000-0000-4000-8000-000000000003';
const offer = 'version.v1, version.bearer.qa.test.only, po.' + id + '.1888000000.' + 'a'.repeat(86);
function upgrade(path: string, origin = 'https://app.local', protocol = offer) {
  vi.stubEnv('API_INTERNAL_URL', 'https://backend.local');
  return relayUpgrade(new NextRequest('https://app.local/api/host-socket/' + path, {
    headers: { host: 'app.local', origin, upgrade: 'websocket', cookie: 'session=unused',
      'sec-websocket-protocol': protocol },
  }));
}

describe('personal WebSocket upgrade', () => {
  afterEach(() => vi.unstubAllEnvs());

  it('forwards browser proof only on the fixed gateway path and discards cookies', () => {
    const { headers } = upgrade('tunnel/' + id);
    expect(headers.get('x-middleware-rewrite')).toBe('https://backend.local/api/v1/hosts/folders/' + id + '/tunnel');
    expect(headers.get('x-middleware-request-x-puppyone-device-id')).toBe('client:' + id);
    expect(headers.get('x-middleware-request-x-puppyone-device-signature')).toHaveLength(88);
    expect(headers.has('x-middleware-request-cookie')).toBe(false);
    expect(headers.get('x-middleware-request-sec-websocket-protocol')).toBe('version.v1, version.bearer.qa.test.only');
    expect(upgrade('screen/' + id).headers.get('x-middleware-rewrite'))
      .toBe('https://backend.local/api/v1/hosts/devices/' + id + '/screen');
  });

  it('rejects unrelated origins, malformed offers, other endpoints and query tokens', () => {
    expect(upgrade('screen/' + id, 'https://evil.local').status).toBe(403);
    expect(upgrade('screen/' + id, undefined, 'version.v1').status).toBe(403);
    expect(upgrade('exec/' + id).status).toBe(403);
    expect(upgrade('screen/' + id + '?token=forbidden').status).toBe(403);
  });
});
