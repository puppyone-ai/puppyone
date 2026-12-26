import { getApiAccessToken } from '@/client/browser/http';

type Identity = { publicKey: string; privateKey: CryptoKey; clientId?: string };
export type Caller = Readonly<{ owner: string; clientId: string }>;

// Passing a device label through React must never pass a signing key.
const credentials = new WeakMap<Caller, CryptoKey>();
function callerFor(owner: string, key: Identity, clientId: string): Caller {
  if (!uuid.test(clientId)) throw new Error('access');
  const caller = Object.freeze({ owner, clientId });
  credentials.set(caller, key.privateKey);
  return caller;
}

type Scope = 'tunnel' | 'screen' | 'ssh-certificate';
const uuid = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/;
const timestamp = () => Math.floor(Date.now() / 1000);

function base64(bytes: ArrayBuffer) {
  return btoa(String.fromCharCode(...new Uint8Array(bytes)));
}

function platform() {
  const ua = navigator.userAgent;
  if (/Android/i.test(ua)) return 'android';
  if (/iPhone|iPad|iPod/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1)) return 'ios';
  if (/Macintosh|Mac OS/.test(ua)) return 'darwin';
  if (/Windows/.test(ua)) return 'win32';
  if (/Linux/.test(ua)) return 'linux';
  throw new Error('unsupported');
}

async function sign(key: CryptoKey, fields: (string | number)[]) {
  return base64(await crypto.subtle.sign('Ed25519', key, new TextEncoder().encode(fields.join('\n'))));
}

// A separate non-exportable signing key for each account in this browser
// profile. Never fall back to a new key after a revocation or a storage error.
function identity(owner: string, save?: Identity): Promise<Identity | undefined> {
  return new Promise((resolve, reject) => {
    const db = indexedDB.open('puppyone-web-access', 1);
    db.onupgradeneeded = () => db.result.createObjectStore('keys');
    db.onerror = db.onblocked = () => reject(new Error('storage'));
    db.onsuccess = () => {
      const tx = db.result.transaction('keys', save ? 'readwrite' : 'readonly');
      const store = tx.objectStore('keys');
      const op = save ? store.put(save, owner) : store.get(owner);
      tx.oncomplete = () => resolve(save ?? op.result);
      tx.onabort = () => reject(new Error('storage'));
      db.result.close();
    };
  });
}

export async function knownCaller(owner: string): Promise<Caller | null> {
  const stored = await identity(owner);
  return stored?.clientId ? callerFor(owner, stored, stored.clientId) : null;
}

async function token() {
  const jwt = await getApiAccessToken();
  if (!jwt) throw new Error('auth');
  return jwt;
}

// A device-proof rejection can be HTTP 401 even for a valid login. Keep it
// local to this connection instead of logging the account out or replaying it.
async function post<T>(path: string, body: object, signal: AbortSignal, proof?: Record<string, string>): Promise<T> {
  const result = await fetch('/api/backend/api/v1/hosts/' + path, {
    method: 'POST', cache: 'no-store', redirect: 'error',
    headers: { Authorization: 'Bearer ' + await token(), 'Content-Type': 'application/json', ...proof },
    body: JSON.stringify(body), signal: AbortSignal.any([signal, AbortSignal.timeout(15000)]),
  });
  if (!result.ok) {
    const failure = await result.json().catch(() => null);
    throw new Error(failure?.detail?.code || 'access');
  }
  return result.json();
}

export async function enroll(owner: string, signal: AbortSignal): Promise<Caller> {
  const create = async () => {
    let key = await identity(owner);
    if (!key) {
      const pair = await crypto.subtle.generateKey('Ed25519', false, ['sign', 'verify']) as CryptoKeyPair;
      key = { publicKey: base64(await crypto.subtle.exportKey('raw', pair.publicKey)), privateKey: pair.privateKey };
      await identity(owner, key);
    }
    if (key.clientId) return callerFor(owner, key, key.clientId);
    const name = 'PuppyOne Web';
    const os = platform();
    const now = timestamp();
    const signature = await sign(key.privateKey, ['puppyone-client-v1', owner, key.publicKey, os, now, name]);
    const { client_id: clientId } = await post<{ client_id: string }>('clients', {
      public_key: key.publicKey, name, platform: os, timestamp: now, signature,
    }, signal);
    if (!uuid.test(clientId)) throw new Error('access');
    await identity(owner, { ...key, clientId });
    return callerFor(owner, key, clientId);
  };
  return navigator.locks ? navigator.locks.request('puppyone-web-access', { signal }, create) : create();
}

async function proof(caller: Caller, scope: Scope, target: string) {
  const now = timestamp();
  const address = 'client:' + caller.clientId;
  const credential = credentials.get(caller);
  if (!credential || !uuid.test(target)) throw new Error('access');
  const signature = await sign(credential, ['puppyone-host-caller-v1', caller.owner, address, scope, target, now]);
  return { address, now, signature };
}

export async function certificate(caller: Caller, registration: string, key: string, signal: AbortSignal) {
  const signed = await proof(caller, 'ssh-certificate', registration);
  return post<{ certificate: string; host_key: string }>(
    'devices/' + registration + '/ssh-certificate', { public_key: key }, signal, {
      'X-PuppyOne-Device-Id': signed.address,
      'X-PuppyOne-Device-Timestamp': String(signed.now),
      'X-PuppyOne-Device-Signature': signed.signature,
    });
}

export async function hostSocket(caller: Caller, kind: 'screen' | 'tunnel', target: string, signal: AbortSignal) {
  const jwt = await token();
  const signed = await proof(caller, kind, target);
  const encoded = signed.signature.replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
  const url = new URL('/api/host-socket/' + kind + '/' + target, location.origin);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  signal.throwIfAborted();
  const socket = new WebSocket(url, [
    'version.v1', 'version.bearer.' + jwt, ['po', caller.clientId, signed.now, encoded].join('.'),
  ]);
  socket.binaryType = 'arraybuffer';
  signal.addEventListener('abort', () => socket.close(), { once: true });
  return socket;
}
