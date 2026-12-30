'use client';

import { accountEnvironment } from '@/client/application/preferences';
import React, { createContext, useContext, useState, useEffect, useCallback, useLayoutEffect, useRef } from 'react';
import {
  getOrganizations,
  getMembers,
  type OrganizationInfo,
  type OrgMember,
} from '@/client/application/projects/organizations';
import { useDirectory, useWithdrawDirectories } from '@/lib/hooks/useDirectory';
import { revealOrganization } from '@/features/workspace/organizationReveal';
import { useAuth } from '@/contexts/AccountProvider';

interface OrganizationContextValue {
  orgs: OrganizationInfo[];
  currentOrg: OrganizationInfo | null;
  /** Display hints only, never a membership or an API request scope. */
  pendingOrgId: string | null;
  isLoading: boolean;
  /** Set when the org list failed to load — lets pages show an error/retry
   *  state instead of spinning forever waiting for a `currentOrg` that will
   *  never arrive. */
  error: Error | null;
  switchOrg: (orgId: string, source?: 'route') => void;
  refreshOrgs: () => Promise<void>;
}

const OrganizationContext = createContext<OrganizationContextValue | null>(null);
const EMPTY_ORGS: OrganizationInfo[] = [];
const EMPTY_MEMBERS: OrgMember[] = [];

export function OrganizationProvider({ children }: { children: React.ReactNode }) {
  const { session, userId, isAuthReady } = useAuth();
  const [selection, setSelection] = useState<{ userId: string; orgId: string; reveal: boolean } | null>(null);

  const {
    data: published, rejected,
    isLoading: isOrgsLoading,
    error: orgsError,
    mutate: mutateOrgs,
  } = useDirectory(
    session && userId ? ['organizations', userId] : null,
    () => getOrganizations(),
  );

  const orgs = published ?? EMPTY_ORGS;
  const withdraw = useWithdrawDirectories();
  useEffect(() => {
    // Only a complete membership result or a definitive rejection revokes
    // a catalog. A transient failure keeps the last confirmed memberships.
    if (userId && (published || rejected)) withdraw(userId, new Set(orgs.map(org => org.id)));
  }, [orgs, published, rejected, userId, withdraw]);

  // Select in the render that receives the list, not one effect/render later.
  // Stored preferences are hints only and must belong to the authorized list.
  // localStorage is partitioned by web origin. Also separate API environments
  // when a single local frontend is pointed at different backends.
  const environment = accountEnvironment();
  const storageKey = `puppyone_current_org:${environment ? environment + ':' : ''}${userId}`;
  let stored: string | null = null;
  try {
    stored = typeof window !== 'undefined' ? localStorage.getItem(storageKey) : null;
  } catch { /* Storage can be disabled; selection remains usable. */ }
  const preferredId = selection?.userId === userId ? selection.orgId : stored;
  const defaults = orgs.filter(o => o.is_default);
  const fallback = orgs.length === 1 ? orgs : defaults;
  const currentOrg = orgs.find(o => o.id === preferredId) ?? (fallback.length === 1 ? fallback[0]! : null);
  const currentOrgId = currentOrg?.id;

  const refreshOrgs = useCallback(async () => {
    await mutateOrgs();
  }, [mutateOrgs]);

  useEffect(() => {
    if (!userId || !session || isOrgsLoading || orgsError) return;
    if (selection?.userId === userId && selection.orgId !== currentOrgId) setSelection(null);
    try {
      if (currentOrgId) localStorage.setItem(storageKey, currentOrgId);
      else localStorage.removeItem(storageKey);
    } catch { /* optional */ }
  }, [currentOrgId, storageKey, userId, selection, session, isOrgsLoading, orgsError]);

  const switchOrg = useCallback((orgId: string, source?: 'route') => {
    if (!userId || !orgId || orgId === currentOrgId || !orgs.some(org => org.id === orgId)) return;
    setSelection({ userId, orgId, reveal: source !== 'route' });
  }, [currentOrgId, orgs, userId]);

  useLayoutEffect(() => {
    if (selection?.reveal && selection.userId === userId && selection.orgId === currentOrgId) {
      return revealOrganization();
    }
  }, [selection, userId, currentOrgId]);

  return (
    <OrganizationContext.Provider
      value={{
        orgs,
        currentOrg,
        pendingOrgId: isOrgsLoading || orgsError ? preferredId : null,
        isLoading: !isAuthReady || isOrgsLoading,
        error: (orgsError as Error) ?? null,
        switchOrg,
        refreshOrgs,
      }}
    >
      {children}
    </OrganizationContext.Provider>
  );
}

// A project link can choose a workspace once. While navigating back home,
// its old metadata must never undo the next explicit workspace choice.
export function useRouteOrganization(
  projectId: string,
  orgId: string | null | undefined,
  { orgs, currentOrg, switchOrg }: OrganizationContextValue,
) {
  const adopted = useRef<{ project: string; org: string } | null>(null);
  useEffect(() => {
    if (!projectId || !orgId || !orgs.some(org => org.id === orgId)) {
      adopted.current = null;
      return;
    }
    if (adopted.current?.project === projectId && adopted.current.org === orgId) return;
    adopted.current = { project: projectId, org: orgId };
    if (currentOrg?.id !== orgId) switchOrg(orgId, 'route');
  }, [projectId, orgId, currentOrg?.id, orgs, switchOrg]);
}

export function useOrganization({ includeMembers = false } = {}) {
  const ctx = useContext(OrganizationContext);
  const { userId } = useAuth();
  const orgId = ctx?.currentOrg?.id;
  // Only Team / member management needs the member directory. Merely mounting
  // the workspace must not enumerate every member (and their profile lookups).
  const { data: members = EMPTY_MEMBERS, isLoading, error, mutate } = useDirectory(
    includeMembers && userId && orgId ? ['org-members', userId, orgId] : null,
    () => getMembers(orgId!),
  );
  const refreshMembers = useCallback(async () => { await mutate(); }, [mutate]);
  if (!ctx) {
    throw new Error('useOrganization must be used within OrganizationProvider');
  }
  return {
    ...ctx,
    members,
    myRole: members.find(member => member.user_id === userId)?.role ?? null,
    isMembersLoading: includeMembers && (ctx.isLoading || isLoading),
    membersError: error,
    refreshMembers,
  };
}
