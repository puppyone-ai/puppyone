import { API_BASE_URL } from '@/client/bindings/environment';
import { accessToken } from './credentials';
import { withAbort } from '@/lib/requestScope';
import { checkOwner } from '../bindings/loginLease';

export type SocketFactory = (url: string, protocols: string[]) => WebSocket;
export const openSocket: SocketFactory = (url, protocols) => new WebSocket(url, protocols);
export const peerSupported = () => typeof RTCPeerConnection !== 'undefined';
export const createPeer = (config: RTCConfiguration) => new RTCPeerConnection(config);

export function socketUrl(endpoint: string, relay = false) {
  const origin = relay ? location.origin : API_BASE_URL.replace(/\/+$/, '');
  const target = new URL(origin + endpoint);
  if (!['http:', 'https:'].includes(target.protocol) || target.username || target.password || target.hash) {
    throw new Error('invalid_destination');
  }
  target.protocol = target.protocol === 'https:' ? 'wss:' : 'ws:';
  return target.href;
}

export async function authenticatedSocket(
  endpoint: string,
  signal: AbortSignal,
  device?: { owner: string; proof: string },
) {
  signal.throwIfAborted();
  const token = await withAbort(accessToken(), signal);
  signal.throwIfAborted();
  if (!token) throw new Error('auth');
  if (device) checkOwner(device.owner);
  const bearer = 'version.bearer.' + token;
  const protocols = device ? ['version.v1', bearer, device.proof] : [bearer];
  const socket = openSocket(socketUrl(endpoint, Boolean(device)), protocols);
  if (device) {
    socket.binaryType = 'arraybuffer';
    const stop = () => socket.close();
    signal.addEventListener('abort', stop, { once: true });
    socket.addEventListener('close', () => signal.removeEventListener('abort', stop), { once: true });
  }
  return { socket, expires: expiration(token) };
}

/** Pull the ``exp`` claim out of a JWT without verifying. We trust
 *  it because we (a) just got it from supabase-js's session storage,
 *  and (b) only use it to decide *when to recycle* — server-side auth
 *  is what actually enforces validity. Returns ``null`` if the token
 *  is malformed; the caller falls back to ``_MAX_TOKEN_LIFETIME_MS``. */
function expiration(token: string): number | null {
  const parts = token.split('.');
  if (parts.length !== 3) return null;
  try {
    // Base64url → base64 → utf-8 JSON. ``atob`` is fine for ASCII
    // claims; if anyone ever puts unicode in ``exp`` we have bigger
    // problems.
    const payload = JSON.parse(
      atob(parts[1].replaceAll('-', '+').replaceAll('_', '/')),
    );
    return typeof payload.exp === 'number' ? payload.exp * 1000 : null;
  } catch {
    return null;
  }
}
