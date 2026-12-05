import { useEffect, useMemo, useRef, useState } from "react";
import {
  heartbeatCloudWorkbenchPresence,
  listCloudOrganizationMembers,
  type DesktopCloudSession,
  type DesktopCloudWorkbenchMemberPresence,
  type MutableSessionHandler,
} from "../../../lib/cloudApi";

const HEARTBEAT_INTERVAL_MS = 15_000;
const PATH_DEBOUNCE_MS = 450;

export type CloudWorkspaceMember = Readonly<{
  userId: string;
  displayName: string;
  email: string | null;
  avatarUrl: string | null;
  role: string;
  here: boolean;
  working: boolean;
  activeAgent: string | null;
  doing: string | null;
  activePath: string | null;
  isCurrentUser: boolean;
}>;

export type CloudWorkspacePresenceState = Readonly<{
  members: readonly CloudWorkspaceMember[];
  activityBuckets: readonly number[];
  activeRuns: number;
}>;

const EMPTY_MEMBERS: readonly CloudWorkspaceMember[] = [];
const EMPTY_BUCKETS: readonly number[] = [];

function toMember(
  raw: DesktopCloudWorkbenchMemberPresence,
  currentUserId: string,
): CloudWorkspaceMember {
  const email = raw.email ?? null;
  const displayName = (raw.display_name || email || raw.user_id).trim();
  return {
    userId: raw.user_id,
    displayName,
    email,
    avatarUrl: raw.avatar_url ?? null,
    role: raw.role || "member",
    here: raw.here,
    working: raw.working,
    activeAgent: raw.active_agent ?? null,
    doing: raw.doing ?? null,
    activePath: raw.active_path ?? null,
    isCurrentUser: raw.user_id === currentUserId,
  };
}

function fallbackSelfMember(session: DesktopCloudSession, activePath: string | null): CloudWorkspaceMember {
  const displayName = session.user_email.split("@")[0] || session.user_email || session.user_id;
  return {
    userId: session.user_id,
    displayName,
    email: session.user_email || null,
    avatarUrl: null,
    role: "owner",
    here: true,
    working: false,
    activeAgent: null,
    doing: null,
    activePath,
    isCurrentUser: true,
  };
}

/**
 * Tracks human Space members currently on this Cloud Computer plus recent
 * Agent activity buckets for live liveries (Star chart & Signal).
 * Falls back cleanly to Space member list or the signed-in user on older servers.
 */
export function useCloudWorkspacePresence({
  projectId,
  orgId,
  activePath = null,
  session,
  apiBaseUrl,
  onSessionChange,
  active,
}: Readonly<{
  projectId: string | null | undefined;
  orgId?: string | null;
  activePath?: string | null;
  session: DesktopCloudSession | null;
  apiBaseUrl: string;
  onSessionChange?: MutableSessionHandler;
  active: boolean;
}>): CloudWorkspacePresenceState {
  const [state, setState] = useState<{
    scope: string;
    members: readonly CloudWorkspaceMember[];
    activityBuckets: readonly number[];
    activeRuns: number;
  } | null>(null);
  const scope = active && session && projectId && apiBaseUrl
    ? JSON.stringify([apiBaseUrl, session.user_id, session.session_generation, projectId])
    : null;
  const activePathRef = useRef<string | null>(activePath);
  activePathRef.current = activePath;
  const unsupportedRef = useRef<string | null>(null);
  const latestRef = useRef(0);

  useEffect(() => {
    if (!scope || !session || !projectId || !apiBaseUrl) return undefined;
    let cancelled = false;

    const loadFallbackMembers = async (reqId: number) => {
      if (!orgId) {
        if (!cancelled && reqId === latestRef.current) {
          setState({
            scope,
            members: [fallbackSelfMember(session, activePathRef.current)],
            activityBuckets: EMPTY_BUCKETS,
            activeRuns: 0,
          });
        }
        return;
      }
      try {
        const rows = await listCloudOrganizationMembers(session, orgId, onSessionChange, apiBaseUrl);
        if (cancelled || reqId !== latestRef.current) return;
        const members = rows.map((row): CloudWorkspaceMember => {
          const isMe = row.user_id === session.user_id;
          return {
            userId: row.user_id,
            displayName: (row.display_name || row.email || row.user_id).trim(),
            email: row.email ?? null,
            avatarUrl: row.avatar_url ?? null,
            role: row.role,
            here: isMe,
            working: false,
            activeAgent: null,
            doing: null,
            activePath: isMe ? activePathRef.current : null,
            isCurrentUser: isMe,
          };
        });
        setState({
          scope,
          members: members.length > 0 ? members : [fallbackSelfMember(session, activePathRef.current)],
          activityBuckets: EMPTY_BUCKETS,
          activeRuns: 0,
        });
      } catch {
        if (!cancelled && reqId === latestRef.current) {
          setState((prev) => prev?.scope === scope ? prev : {
            scope,
            members: [fallbackSelfMember(session, activePathRef.current)],
            activityBuckets: EMPTY_BUCKETS,
            activeRuns: 0,
          });
        }
      }
    };

    const poll = async () => {
      const reqId = ++latestRef.current;
      if (unsupportedRef.current === scope) {
        await loadFallbackMembers(reqId);
        return;
      }
      try {
        const response = await heartbeatCloudWorkbenchPresence(
          session,
          projectId,
          { active_path: activePathRef.current ?? null },
          onSessionChange,
          apiBaseUrl,
        );
        if (cancelled || reqId !== latestRef.current) return;
        const mapped = response.members.map((item) => toMember(item, session.user_id));
        setState({
          scope,
          members: mapped.length > 0 ? mapped : [fallbackSelfMember(session, activePathRef.current)],
          activityBuckets: response.activity_buckets ?? EMPTY_BUCKETS,
          activeRuns: response.active_runs ?? 0,
        });
      } catch (error) {
        if (cancelled || reqId !== latestRef.current) return;
        const status = (error as { status?: number })?.status;
        if (status === 404 || status === 405) {
          unsupportedRef.current = scope;
          await loadFallbackMembers(reqId);
          return;
        }
        setState((prev) => prev?.scope === scope ? prev : {
          scope,
          members: [fallbackSelfMember(session, activePathRef.current)],
          activityBuckets: EMPTY_BUCKETS,
          activeRuns: 0,
        });
      }
    };

    void poll();
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void poll();
    }, HEARTBEAT_INTERVAL_MS);
    const onVisible = () => {
      if (document.visibilityState === "visible") void poll();
    };
    document.addEventListener("visibilitychange", onVisible);

    return () => {
      cancelled = true;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
      if (unsupportedRef.current !== scope) {
        void heartbeatCloudWorkbenchPresence(
          session,
          projectId,
          { leaving: true },
          undefined,
          apiBaseUrl,
        ).catch(() => undefined);
      }
    };
  }, [apiBaseUrl, onSessionChange, orgId, projectId, scope, session]);

  // Debounced path heartbeat when switching active files in the ADE.
  useEffect(() => {
    if (!scope || !session || !projectId || !apiBaseUrl || unsupportedRef.current === scope) return undefined;
    const timer = window.setTimeout(() => {
      void heartbeatCloudWorkbenchPresence(
        session,
        projectId,
        { active_path: activePath ?? null },
        onSessionChange,
        apiBaseUrl,
      ).then((response) => {
        const mapped = response.members.map((item) => toMember(item, session.user_id));
        setState({
          scope,
          members: mapped.length > 0 ? mapped : [fallbackSelfMember(session, activePath)],
          activityBuckets: response.activity_buckets ?? EMPTY_BUCKETS,
          activeRuns: response.active_runs ?? 0,
        });
      }).catch(() => undefined);
    }, PATH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [activePath, apiBaseUrl, onSessionChange, projectId, scope, session]);

  return useMemo(() => {
    if (!scope) {
      return { members: EMPTY_MEMBERS, activityBuckets: EMPTY_BUCKETS, activeRuns: 0 };
    }
    if (state?.scope === scope) {
      return {
        members: state.members,
        activityBuckets: state.activityBuckets,
        activeRuns: state.activeRuns,
      };
    }
    return {
      members: session ? [fallbackSelfMember(session, activePath)] : EMPTY_MEMBERS,
      activityBuckets: EMPTY_BUCKETS,
      activeRuns: 0,
    };
  }, [activePath, scope, session, state]);
}
