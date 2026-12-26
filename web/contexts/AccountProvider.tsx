'use client';

import React, { createContext, useContext, useMemo, useState, useEffect, useRef } from 'react';
import { usePathname } from 'next/navigation';
import {
  openAccount, type Account, type AccountSession, type LoginIntent, type SignInProvider,
} from '@/client/application/account';

type AuthContextValue = {
  session: AccountSession | null;
  userId: string | null;
  isAuthReady: boolean;
  authError: string | null;
  availableProviders: SignInProvider[];
  loginIntent: LoginIntent | null;
  finishSignIn: () => Promise<string>;
  signInWithProvider: (provider: 'google' | 'github') => Promise<void>;
  /** Email a 6-digit code. `createUser` false never creates an account. */
  signInWithOtp: (email: string, options: { createUser: boolean; fullName?: string }) => Promise<void>;
  signInWithEmail: (email: string, password: string) => Promise<void>;
  signUpWithEmail: (
    email: string,
    password: string,
    fullName?: string
  ) => Promise<{ needsEmailConfirmation: boolean; alreadyRegistered: boolean }>;
  verifyEmailOtp: (email: string, token: string) => Promise<void>;
  resendConfirmation: (email: string) => Promise<void>;
  resetPassword: (email: string) => Promise<void>;
  updatePassword: (newPassword: string) => Promise<void>;
  /** The reset page owns the success countdown and the return to login. */
  endRecoverySession: () => Promise<void>;
  signOut: () => Promise<void>;
};

const AuthContext = createContext<AuthContextValue | undefined>(undefined);

export function AccountProvider({ children }: { children: React.ReactNode }) {
  const [account, setAccount] = useState<Account | null>(null);
  const [session, setSession] = useState<AccountSession | null>(null);
  const [isAuthReady, setIsAuthReady] = useState(false);

  const pathname = usePathname();
  const runtimeRef = useRef<{ path: string; login: Promise<Account> } | null>(
    null
  );
  const [authError, setAuthError] = useState<string | null>(null);
  const [availableProviders, setAvailableProviders] = useState<SignInProvider[]>([]);
  const [loginIntent, setLoginIntent] = useState<LoginIntent | null>(null);

  useEffect(() => {
    // Connector authorization codes belong to the connector, not Supabase Auth.
    if (window.location.pathname.startsWith('/oauth/')) {
      setAccount(null);
      setSession(null);
      setLoginIntent(null);
      setIsAuthReady(true);
      return;
    }
    let active = true;
    setIsAuthReady(false);
    setAuthError(null);
    let unsubscribe = () => {};
    async function prepare() {
      // Keep one coordinator through Strict Mode's effect replay and keep
      // any prior route's observer from winning a pending session read.
      const path = window.location.pathname + window.location.search;
      if (runtimeRef.current?.path !== path) {
        runtimeRef.current = {
          path, login: openAccount(new URL(window.location.href), window.sessionStorage),
        };
      }
      const login = await runtimeRef.current.login;
      if (!active) return;
      setLoginIntent(login.intent);
      let notified = false;
      unsubscribe = login.watch(value => {
        notified = true;
        if (active) setSession(value);
      });
      const providers = await login.initialize();
      if (!active) return;
      const initial = await login.session();
      if (!active) return;
      if (!notified) setSession(initial);
      setAvailableProviders(providers);
      setAccount(login);
      setIsAuthReady(true);
      void login.discoverProviders().then(discovered => {
        if (active) setAvailableProviders(discovered);
      });
    }
    void prepare().catch(error => {
      if (!active) return;
      setAccount(null);
      setSession(null);
      setAuthError(error instanceof Error ? error.message : 'Unable to prepare sign-in.');
      setIsAuthReady(false);
    });
    return () => { active = false; unsubscribe(); };
  }, [pathname]);

  const value = useMemo<AuthContextValue>(() => {
    const current = () => {
      if (!account || !isAuthReady) throw new Error('Auth client is not ready.');
      return account;
    };

    return {
      session,
      userId: session?.user.id ?? null,
      isAuthReady,
      authError,
      availableProviders,
      loginIntent,
      finishSignIn: async () => current().finish(),
      signInWithProvider: async provider => current().signInWithProvider(provider),
      signInWithOtp: async (email, options) => current().signInWithOtp(email, options),
      signInWithEmail: async (email, password) => current().signInWithEmail(email, password),
      signUpWithEmail: async (email, password, name) => current().signUpWithEmail(email, password, name),
      verifyEmailOtp: async (email, code) => current().verifyEmailOtp(email, code),
      resendConfirmation: async email => current().resendConfirmation(email),
      resetPassword: async email => current().resetPassword(email),
      updatePassword: async password => current().updatePassword(password),
      endRecoverySession: async () => current().revokeLocalSession(),
      async signOut() {
        try {
          await account?.revokeLocalSession();
        } catch (error) {
          console.error('Local sign-out failed', error);
        } finally {
          window.location.href = '/login';
        }
      },
    };
  }, [account, session, isAuthReady, authError, availableProviders, loginIntent]);

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth() {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error('useAuth must be used within AccountProvider');
  return ctx;
}
