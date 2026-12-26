import { createBrowserClient } from '@supabase/ssr';
import { safeNext } from '@/lib/safeNext';
import { currentLogin, observeLogin, retireLogin } from '../application/login';

function _initSupabase() {
  const url = process.env.NEXT_PUBLIC_SUPABASE_URL;
  const key = process.env.NEXT_PUBLIC_SUPABASE_ANON_KEY;
  if (!url || !key) {
    throw new Error(
      'NEXT_PUBLIC_SUPABASE_URL and NEXT_PUBLIC_SUPABASE_ANON_KEY must be set'
    );
  }
  return createBrowserClient(url, key);
}

let _supabase: ReturnType<typeof _initSupabase> | null = null;

function getSupabase() {
  if (!_supabase) {
    _supabase = _initSupabase();
  }
  return _supabase;
}

type Credential = { access_token?: string; expires_at?: number; user?: { id: string } };
let token: string | null = null;
let validUntil = 0;
let revision = 0;
let subscribed = false;
let reading: Promise<string | null> | undefined;
let refreshing: Promise<string | null> | undefined;

function cache(session: Credential | null | undefined) {
  token = session?.access_token || null;
  validUntil = token && session?.expires_at ? session.expires_at * 1000 : 0;
  revision++;
  const previous = currentLogin();
  if (session?.user) observeLogin(session.user.id);
  else if (!token) observeLogin(null);
  if (previous.aborted) reading = refreshing = undefined;
}

function subscribe() {
  if (subscribed) return;
  getSupabase().auth.onAuthStateChange((event, session) => {
    if (event === 'SIGNED_OUT') {
      reading = refreshing = undefined;
      retireLogin();
    }
    cache(session);
  });
  subscribed = true;
}

// A stale getSession must not overwrite a refreshed token or restore a
// signed-out account. The original caller remains bound to its own login.
async function read(refresh: boolean) {
  const login = currentLogin();
  const started = revision;
  const auth = getSupabase().auth;
  const result = refresh ? await auth.refreshSession() : await auth.getSession();
  login.throwIfAborted();
  if (started !== revision) return token;
  if (result.error) return null;
  cache(result.data.session);
  login.throwIfAborted();
  return token;
}

export async function accessToken() {
  subscribe();
  if (refreshing) return refreshing;
  if (token && Date.now() < validUntil - 60_000) return token;
  if (reading) return reading;
  const pending = read(false);
  reading = pending;
  try { return await pending; }
  finally { if (reading === pending) reading = undefined; }
}

export async function refreshToken(rejected: string | null) {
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
    const login = currentLogin();
    const finish = () => { if (login === currentLogin() || !token) go(); };
    void Promise.resolve(getSupabase().auth.signOut({ scope: 'local' })).then(finish, finish);
  } catch { go(); }
}
