import { createBrowserClient } from '@supabase/ssr';
import type { Session, SupabaseClient } from '@supabase/supabase-js';
import { safeNext } from '@/lib/safeNext';
import { currentLogin, observeLogin, retireLogin } from '../bindings/loginLease';
import { admitAccount } from '../bindings/account';

let client: SupabaseClient | undefined;
let session: Session | null = null;
let token: string | null = null;
let validUntil = 0;
let revision = 0;
let signedOut = false;
let reading: Promise<string | null> | undefined;
let refreshing: Promise<string | null> | undefined;
let unsubscribe: (() => void) | undefined;
const observers = new Set<(value: Session | null) => void>();

function cache(value: Session | null) {
  session = value;
  token = value?.access_token || null;
  validUntil = token && value?.expires_at ? value.expires_at * 1000 : 0;
  revision++;
  const previous = currentLogin();
  if (value?.user) observeLogin(value.user.id);
  else if (!token) observeLogin(null);
  if (previous.aborted) reading = refreshing = undefined;
}

export function invalidateCredentials() {
  if (signedOut) return;
  signedOut = true;
  reading = refreshing = undefined;
  retireLogin();
  cache(null);
  for (const update of observers) update(null);
}

function subscribe(source: SupabaseClient) {
  admitAccount('account.subscribe');
  const result = source.auth.onAuthStateChange((event, value) => {
    if (client !== source) return;
    if (event === 'SIGNED_OUT') return invalidateCredentials();
    if (event === 'SIGNED_IN') signedOut = false;
    // An obsolete refresh or initial session must not resurrect a logout.
    if (signedOut) return;
    cache(value);
    for (const update of observers) update(value);
  });
  return () => result?.data.subscription.unsubscribe();
}

// The normal browser account and authenticated network requests share one
// SDK instance. Delegated Desktop/website attempts never attach here.
export function attachWebAccount(url: string, key: string) {
  admitAccount('account.open');
  const source = createBrowserClient(url, key) as unknown as SupabaseClient;
  if (source !== client) {
    unsubscribe?.();
    if (client) {
      invalidateCredentials();
      signedOut = false;
    }
    client = source;
    unsubscribe = subscribe(source);
  }
  return source;
}

function getSupabase() {
  if (client) return client;
  const url = process.env.NEXT_PUBLIC_SUPABASE_URL;
  const key = process.env.NEXT_PUBLIC_SUPABASE_ANON_KEY;
  if (!url || !key) throw new Error('Supabase is not configured');
  return attachWebAccount(url, key);
}

export function watchAccount(listener: (value: Session | null) => void) {
  observers.add(listener);
  return () => { observers.delete(listener); };
}

export async function initialAccount() {
  const started = revision;
  admitAccount('account.readSession');
  const result = await getSupabase().auth.getSession();
  if (started === revision && !signedOut) cache(result.error ? null : result.data.session);
  return session;
}

// A stale getSession must not overwrite a refreshed token or restore a
// signed-out account. The original caller remains bound to its own login.
async function read(refresh: boolean) {
  const login = currentLogin();
  const started = revision;
  const auth = getSupabase().auth;
  admitAccount(refresh ? 'account.refresh' : 'account.readSession');
  const result = refresh ? await auth.refreshSession() : await auth.getSession();
  login.throwIfAborted();
  if (started !== revision) return token;
  if (result.error) return null;
  cache(result.data.session);
  login.throwIfAborted();
  return token;
}

export async function accessToken() {
  if (signedOut) return null;
  getSupabase();
  if (refreshing) return refreshing;
  if (token && Date.now() < validUntil - 60_000) return token;
  if (reading) return reading;
  const pending = read(false);
  reading = pending;
  try { return await pending; }
  finally { if (reading === pending) reading = undefined; }
}

export async function refreshToken(rejected: string | null) {
  if (signedOut) return null;
  if (token && token !== rejected) return token;
  if (refreshing) return refreshing;
  revision++;
  token = null;
  validUntil = 0;
  const pending = read(true);
  refreshing = pending;
  try { return await pending; }
  finally { if (refreshing === pending) refreshing = undefined; }
}

let redirecting = false;

export function expireLogin() {
  if (typeof window === 'undefined' || redirecting || window.location.pathname.startsWith('/login')) return;
  redirecting = true;
  const returnTo = window.location.pathname + window.location.search;
  const target = new URL('/login', window.location.origin);
  target.searchParams.set('session', 'expired');
  if (safeNext(returnTo)) target.searchParams.set('redirect', returnTo);
  const go = () => { window.location.href = target.pathname + target.search; };
  try {
    admitAccount('account.signOut');
    invalidateCredentials();
    const login = currentLogin();
    const finish = () => { if (login === currentLogin() || !token) go(); };
    void Promise.resolve(getSupabase().auth.signOut({ scope: 'local' })).then(finish, finish);
  } catch { go(); }
}
