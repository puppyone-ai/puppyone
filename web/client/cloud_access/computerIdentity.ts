import { currentLogin, checkOwner } from '../application/login';
import { deviceProof } from '../bindings/api';

type Identity = { publicKey: string; privateKey: CryptoKey; clientId?: string };
export type Caller = Readonly<{ owner: string; clientId: string }>;

// Passing a device label through React must never pass a signing key.
const credentials = new WeakMap<Caller, { key: CryptoKey; login: AbortSignal }>();
function callerFor(owner: string, key: Identity, clientId: string): Caller {
  checkOwner(owner);
  if (!uuid.test(clientId)) throw new Error('access');
  const caller = Object.freeze({ owner, clientId });
  credentials.set(caller, { key: key.privateKey, login: currentLogin() });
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
  const login = currentLogin();
  const stored = await identity(owner);
  login.throwIfAborted();
  return stored?.clientId ? callerFor(owner, stored, stored.clientId) : null;
}

export async function enroll(owner: string, cancelled: AbortSignal): Promise<Caller> {
  const signal = AbortSignal.any([cancelled, currentLogin()]);
  signal.throwIfAborted();
  checkOwner(owner);
  const create = async () => {
    let key = await identity(owner);
    if (!key) {
      const pair = await crypto.subtle.generateKey('Ed25519', false, ['sign', 'verify']) as CryptoKeyPair;
      key = { publicKey: base64(await crypto.subtle.exportKey('raw', pair.publicKey)), privateKey: pair.privateKey };
      await identity(owner, key);
    }
    signal.throwIfAborted();
    if (key.clientId) return callerFor(owner, key, key.clientId);
    const name = 'PuppyOne Web';
    const os = platform();
    const now = timestamp();
    const signature = await sign(key.privateKey, ['puppyone-client-v1', owner, key.publicKey, os, now, name]);
    const { client_id: clientId } = await deviceProof<{ client_id: string }>(['computers.enroll'], owner, {
      signal, body: { public_key: key.publicKey, name, platform: os, timestamp: now, signature },
    });
    signal.throwIfAborted();
    if (!uuid.test(clientId)) throw new Error('access');
    await identity(owner, { ...key, clientId });
    signal.throwIfAborted();
    return callerFor(owner, key, clientId);
  };
  return navigator.locks ? navigator.locks.request('puppyone-web-access', { signal }, create) : create();
}

async function proof(caller: Caller, scope: Scope, target: string) {
  const now = timestamp();
  const address = 'client:' + caller.clientId;
  const credential = credentials.get(caller);
  if (!credential || !uuid.test(target)) throw new Error('access');
  credential.login.throwIfAborted();
  checkOwner(caller.owner);
  const signature = await sign(credential.key, ['puppyone-host-caller-v1', caller.owner, address, scope, target, now]);
  credential.login.throwIfAborted();
  return { address, now, signature, login: credential.login };
}

export async function certificate(caller: Caller, registration: string, key: string, signal: AbortSignal) {
  const signed = await proof(caller, 'ssh-certificate', registration);
  return deviceProof<{ certificate: string; host_key: string }>(['computers.certificate', registration], caller.owner, {
    body: { public_key: key },
    signal: AbortSignal.any([signal, signed.login]),
    proof: {
      'X-PuppyOne-Device-Id': signed.address,
      'X-PuppyOne-Device-Timestamp': String(signed.now),
      'X-PuppyOne-Device-Signature': signed.signature,
    },
  });
}

export async function relayProof(caller: Caller, kind: 'screen' | 'tunnel', target: string) {
  const signed = await proof(caller, kind, target);
  const encoded = signed.signature.replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
  return {
    owner: caller.owner, login: signed.login,
    proof: ['po', caller.clientId, signed.now, encoded].join('.'),
  };
}
