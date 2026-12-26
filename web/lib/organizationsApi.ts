import { json as sendJson } from '@/client/cloud_access/api';

export type OrganizationInfo = {
  /** Unified Space; historical server fields do not select another membership model. */
  kind?: "space";
  is_default?: boolean;
  role?: string | null;
  can_create_projects?: boolean;
  can_manage_space?: boolean;
  id: string;
  name: string;
  slug: string;
  avatar_url?: string | null;
  type?: string;
  plan: string;
  billing_plan_id?: string | null;
  seat_limit: number;
  created_at: string;
  member_count?: number;
};

export type OrganizationEntitlements = {
  org_id: string;
  plan_id: string;
  status: string;
  source: string;
  entitlements: {
    features?: Record<string, boolean>;
    limits?: Record<string, number | string | null>;
    allow?: Record<string, string[] | string | null>;
  };
  current_period_end?: string | null;
  effective_until?: string | null;
  created_at?: string | null;
  updated_at?: string | null;
};

export type OrgMember = {
  id: string;
  user_id: string;
  email?: string | null;
  display_name?: string | null;
  avatar_url?: string | null;
  role: 'owner' | 'member' | 'viewer';
  joined_at: string;
};

export type OrgInvitation = {
  id: string;
  email: string;
  role: string;
  status: string;
  expires_at: string;
  created_at: string;
  /** Secret accept token. Returned to the inviter (owner) only.
   *  Treat as sensitive. */
  token?: string | null;
  /** Pre-built absolute URL: ``{frontend_origin}/invite/{token}``.
   *  The inviter copies this to share manually. */
  invite_url?: string | null;
  /** True iff the server's best-effort email dispatch reported
   *  success. Independent of whether the row was created — the row is
   *  always there, the email may not be. */
  email_sent?: boolean;
  /** Short tag describing why the email wasn't sent (e.g.
   *  ``recipient_exists`` for "the email is already a Puppyone user,
   *  Supabase doesn't re-invite — share the link manually"). */
  email_error?: string | null;
};

export type AcceptInvitationResult = {
  member_id: string;
  org_id: string;
  org_name: string;
  org_slug: string;
  role: string;
};

export async function getOrganizations(): Promise<OrganizationInfo[]> {
  return sendJson<OrganizationInfo[]>(['organizations.list']);
}

export async function getOrganization(orgId: string): Promise<OrganizationInfo> {
  return sendJson<OrganizationInfo>(['organizations.read', orgId]);
}

export async function getOrganizationEntitlements(orgId: string): Promise<OrganizationEntitlements> {
  return sendJson<OrganizationEntitlements>(['organizations.entitlements', orgId]);
}

export async function createOrganization(name: string, slug?: string): Promise<OrganizationInfo> {
  return sendJson<OrganizationInfo>(
    ['organizations.create'],
    {
      body: JSON.stringify({ name, slug }),
    },
  );
}

export async function updateOrganization(
  orgId: string,
  data: { name?: string; avatar_url?: string }
): Promise<OrganizationInfo> {
  return sendJson<OrganizationInfo>(
    ['organizations.update', orgId],
    {
      body: JSON.stringify(data),
    },
  );
}

export async function deleteOrganization(orgId: string): Promise<void> {
  return sendJson<void>(['organizations.remove', orgId]);
}

export async function getMembers(orgId: string): Promise<OrgMember[]> {
  return sendJson<OrgMember[]>(['organizations.members', orgId]);
}

export async function inviteMember(
  orgId: string,
  email: string,
  role: string = 'member'
): Promise<OrgInvitation> {
  return sendJson<OrgInvitation>(
    ['organizations.invite', orgId],
    {
      body: JSON.stringify({ email, role }),
    },
  );
}

export async function updateMemberRole(
  orgId: string,
  targetUserId: string,
  role: string
): Promise<void> {
  return sendJson<void>(['organizations.assignRole', orgId, targetUserId], { body: JSON.stringify({ role }) });
}

export async function removeMember(orgId: string, targetUserId: string): Promise<void> {
  return sendJson<void>(['organizations.removeMember', orgId, targetUserId]);
}

export async function leaveOrganization(orgId: string): Promise<void> {
  return sendJson<void>(['organizations.leave', orgId]);
}

export async function getInvitations(orgId: string): Promise<OrgInvitation[]> {
  return sendJson<OrgInvitation[]>(['organizations.invitations', orgId]);
}

export async function revokeInvitation(orgId: string, invitationId: string): Promise<void> {
  return sendJson<void>(['organizations.cancelInvitation', orgId, invitationId]);
}

export async function acceptInvitation(token: string): Promise<AcceptInvitationResult> {
  return sendJson<AcceptInvitationResult>(['organizations.acceptInvitation', token]);
}
