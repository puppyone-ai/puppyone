'use client';

import { useState } from 'react';
import { Check, Copy, UserPlus } from 'lucide-react';
import { inviteMember, type OrgInvitation } from '@/client/application/projects/organizations';
import { useOrganization } from '@/contexts/OrganizationContext';
import { useAdeI18n } from '../i18n';
import { memberAvatarColor, memberAvatarInitial } from '../livery/liveryEngine';

function Invite({ id }: { id: string }) {
  const { t } = useAdeI18n();
  const [email, setEmail] = useState('');
  const [role, setRole] = useState<'member' | 'viewer'>('member');
  const [pending, setPending] = useState(false);
  const [failed, setFailed] = useState(false);
  const [invitation, setInvitation] = useState<OrgInvitation>();
  const [copy, setCopy] = useState<'ready' | 'copied' | 'failed'>('ready');
  return (
    <section className="ade-settings-invite">
      <h3><UserPlus size={16} />{t('settings.invite')}</h3>
      <form onSubmit={async event => {
        event.preventDefault();
        if (!email.trim() || pending) return;
        setPending(true);
        setFailed(false);
        setCopy('ready');
        setInvitation(undefined);
        try {
          const next = await inviteMember(id, email.trim(), role);
          setInvitation(next);
          setEmail('');
        } catch {
          setFailed(true);
        } finally {
          setPending(false);
        }
      }}>
        <input className="ade-settings-input" type="email" aria-label={t('settings.email')} required
          disabled={pending} placeholder={t('settings.email')} value={email} onChange={e => setEmail(e.target.value)} />
        <select className="ade-settings-input" aria-label={t('settings.role')} value={role} disabled={pending}
          onChange={e => setRole(e.target.value === 'viewer' ? 'viewer' : 'member')}>
          <option value="member">{t('settings.memberRole')}</option>
          <option value="viewer">{t('settings.viewerRole')}</option>
        </select>
        <button type="submit" className="ade-settings-action" disabled={pending || !email.trim()}>{t('settings.inviteOne')}</button>
      </form>
      {failed && <p role="alert">{t('settings.inviteFailed')}</p>}
      {invitation && <div className="ade-setting-line" role="status">
        <span>{t('settings.invited', { email: invitation.email })}</span>
        {invitation.invite_url && <button className="ade-settings-action" type="button" onClick={async () => {
          try {
            await navigator.clipboard.writeText(invitation.invite_url!);
            setCopy('copied');
          } catch { setCopy('failed'); }
        }}>{copy === 'copied' ? <Check size={14} /> : <Copy size={14} />}
          {t(copy === 'copied' ? 'copied' : 'settings.inviteLink')}</button>}
      </div>}
      {copy === 'failed' && <p role="alert">{t('settings.inviteLinkFailed')}</p>}
    </section>
  );
}

export function Members() {
  const { t } = useAdeI18n();
  const { currentOrg, members, isMembersLoading, membersError, myRole, refreshMembers } =
    useOrganization({ includeMembers: true });
  if (!currentOrg) return null;
  if (isMembersLoading) return <p role="status">{t('settings.busy')}</p>;
  if (membersError) return <p role="alert">
    {t('settings.rosterError')} <button type="button" className="ade-settings-action"
      onClick={() => void refreshMembers().catch(() => {})}>{t('retry')}</button>
  </p>;
  const roles = { owner: 'settings.ownerRole', viewer: 'settings.viewerRole', member: 'settings.memberRole' } as const;
  return <div className="ade-settings-details">
    {myRole === 'owner' && (!currentOrg.role || currentOrg.role === 'owner') && <Invite key={currentOrg.id} id={currentOrg.id} />}
    {members.map(member => <div key={member.user_id} className="ade-setting-line">
      <span aria-hidden="true" className="ade-account-avatar" style={{ background: memberAvatarColor(member.user_id) }}>
        {memberAvatarInitial(member.display_name ?? null, member.email ?? null)}
      </span>
      <span className="ade-settings-clip">{member.display_name || member.email || member.user_id}</span>
      <strong>{t(roles[member.role])}</strong>
    </div>)}
  </div>;
}
