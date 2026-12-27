import type { SupabaseClient } from '@supabase/supabase-js';
import { getEmailConfirmUrl, getPasswordResetRedirectUrl } from '@/lib/auth-urls';
import { invalidateCredentials } from '../credentials';
import { admitAccount } from '../../bindings/account';

export function accountActions(supabase: SupabaseClient, web: boolean) {
  const signInWithOtp = async (
    email: string,
    { createUser, fullName }: { createUser: boolean; fullName?: string }
  ) => {
    admitAccount('account.signInWithOtp');
    const { error } = await supabase.auth.signInWithOtp({
      email,
      options: {
        shouldCreateUser: createUser,
        ...(fullName ? { data: { full_name: fullName } } : {}),
        emailRedirectTo: getEmailConfirmUrl(),
      },
    });
    if (error) {
      throw error;
    }
  };

  const signInWithEmail = async (email: string, password: string) => {
    admitAccount('account.signInWithPassword');
    const { error } = await supabase.auth.signInWithPassword({
      email,
      password,
    });
    if (error) {
      throw error;
    }
  };

  const signUpWithEmail = async (email: string, password: string, fullName?: string) => {

    admitAccount('account.signUp');
    const { data, error } = await supabase.auth.signUp({
      email,
      password,
      // The backend's first-sign-in initialization reads `full_name`.
      ...(fullName ? { options: { data: { full_name: fullName } } } : {}),
    });

    if (error) {
      throw error;
    }

    // With email confirmation on, Supabase answers a sign-up for an address
    // that already has an account with 200, a user without identities, and
    // sends no email.
    const alreadyRegistered = Array.isArray(data.user?.identities) && data.user.identities.length === 0;
    // A user without a session must confirm the email with the code.
    const needsEmailConfirmation = !alreadyRegistered && !data.session && !!data.user;

    return { needsEmailConfirmation, alreadyRegistered };
  };

  const verifyEmailOtp = async (email: string, token: string) => {
    admitAccount('account.verifyOtp');
    const { data, error } = await supabase.auth.verifyOtp({
      email,
      token,
      type: 'email',
    });
    if (error) {
      throw error;
    }
    if (!data.session) {
      throw new Error('Verification succeeded but no session was returned.');
    }
  };

  const resendConfirmation = async (email: string) => {
    admitAccount('account.resend');
    const { error } = await supabase.auth.resend({
      type: 'signup',
      email,
    });
    if (error) {
      throw error;
    }
  };

  const resetPassword = async (email: string) => {

    admitAccount('account.resetPassword');
    const { error } = await supabase.auth.resetPasswordForEmail(email, {
      redirectTo: getPasswordResetRedirectUrl(),
    });

    if (error) {
      throw error;
    }
  };

  const updatePassword = async (newPassword: string) => {
    admitAccount('account.updateUser');
    const { error } = await supabase.auth.updateUser({ password: newPassword });
    if (error) {
      throw error;
    }
  };

  const revokeLocalSession = async () => {
    if (web) invalidateCredentials();
    // Revoke the browser refresh token without affecting independent Desktop sessions.
    admitAccount('account.signOut');
    const { error } = await supabase.auth.signOut({ scope: 'local' });
    if (error) throw error;
  };

  return {
    signInWithOtp, signInWithEmail, signUpWithEmail, verifyEmailOtp,
    resendConfirmation, resetPassword, updatePassword, revokeLocalSession,
  };
}
