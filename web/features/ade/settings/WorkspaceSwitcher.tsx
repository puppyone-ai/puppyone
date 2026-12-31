'use client';

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Check, ChevronsUpDown, Plus } from 'lucide-react';
import { createOrganization, type OrganizationInfo } from '@/client/application/projects/organizations';
import { useDeployment } from '@/contexts/Deployment';
import { revealOrganization } from '@/contexts/workspace/organizationReveal';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeI18n } from '../i18n';
import { AdeMenu } from '../menu/AdeMenu';
import { memberAvatarColor, memberAvatarInitial } from '../livery/liveryEngine';
import { spaceDisplayName } from '../store/machineCatalog';

export function AccountAvatar() {
  const { userId, userEmail, userName, userAvatarUrl } = useAdeRuntime();
  return (
    <span
      className="ade-account-avatar"
      aria-hidden="true"
      style={{
        backgroundColor: userAvatarUrl ? 'transparent' : memberAvatarColor(userId ?? userEmail ?? 'user'),
      }}
    >
      {userAvatarUrl ? (
        <img src={userAvatarUrl} alt="" className="ade-account-avatar-img" />
      ) : (
        memberAvatarInitial(userName, userEmail)
      )}
    </span>
  );
}

export function planName(plan: string | null | undefined) {
  if (['plus', 'personal', 'team_v2'].includes(plan ?? '')) return 'Pro';
  if (['business', 'pro', 'team', 'enterprise_v2', 'enterprise'].includes(plan ?? '')) return 'Team';
  return plan === 'free' ? 'Free' : null;
}

function NewOrganization({ select }: { select: (id: string) => void }) {
  const { t } = useAdeI18n();
  const { orgs, refreshOrgs } = useAdeRuntime();
  const [name, setName] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [created, setCreated] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  // Re-read membership before activating the new organization. Closing the
  // menu while this is in flight must not change the user's selection later.
  useEffect(() => {
    if (created && orgs.some(org => org.id === created)) select(created);
  }, [created, orgs, select]);

  if (name === null) return (
    <button type="button" role="menuitem" className="ade-menu-item" onClick={() => setName('')}>
      <Plus size={14} /><span className="ade-menu-item-label">{t('settings.menu.new')}</span>
    </button>
  );
  return (
    <form className="ade-workspace-form" onKeyDown={event => { if (event.key !== 'Escape') event.stopPropagation(); }} onSubmit={async event => {
      event.preventDefault();
      if (!name.trim() || pending) return;
      setPending(true);
      setFailed(false);
      try {
        if (!created) setCreated((await createOrganization(name.trim())).id);
        await refreshOrgs();
      } catch {
        setFailed(true);
      } finally {
        setPending(false);
      }
    }}>
      <div className="ade-collab-input-row">
        <input autoFocus className="ade-collab-email-input" value={name} disabled={pending || !!created}
          aria-label={t('settings.workspaceName')} placeholder={t('settings.workspaceName')} onChange={e => setName(e.target.value)} />
        <button type="submit" className="ade-btn ade-btn-secondary" disabled={!name.trim() || pending}>
          {created ? t('sb.refreshOrg') : t('dr.create')}
        </button>
      </div>
      {failed && <span role="alert">{t('sb.orgFailed')}</span>}
    </form>
  );
}

function WorkspaceMark({ org }: { org: OrganizationInfo }) {
  return <span aria-hidden="true" className="ade-workspace-mark" style={{ background: memberAvatarColor(org.id) }}>
    {org.avatar_url ? <img src={org.avatar_url} alt="" /> : memberAvatarInitial(org.name, '')}
  </span>;
}

export function WorkspaceSwitcher({ inMenu = false, onSelect, currentPlan }: {
  inMenu?: boolean;
  onSelect?: () => void;
  currentPlan?: string | null;
}) {
  const { orgs, currentOrg, switchOrg, goHome, dark } = useAdeRuntime();
  const { t } = useAdeI18n();
  const { billing } = useDeployment();
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const flyout = useRef<HTMLDivElement>(null);
  const leave = useRef<number | undefined>(undefined);
  const focusOnOpen = useRef(false);
  const dismiss = useCallback(() => {
    window.clearTimeout(leave.current);
    setOpen(false);
  }, []);
  const selected = currentOrg?.id;
  const select = useCallback((id: string) => {
    const update = () => {
      dismiss();
      onSelect?.();
      const moved = id !== selected && orgs.some(org => org.id === id) && goHome();
      if (moved) switchOrg(id);
      return moved;
    };
    if (id === selected) update();
    else revealOrganization(memberAvatarColor(id), dark, update);
  }, [dark, dismiss, goHome, onSelect, orgs, selected, switchOrg]);

  useLayoutEffect(() => {
    const menu = flyout.current;
    const button = trigger.current;
    if (!open || !menu || !button) return;
    const position = () => {
      const rect = button.getBoundingClientRect();
      const row = Math.floor(rect.top - 5);
      const x = Math.min(rect.right + 13, window.innerWidth - menu.offsetWidth - 8);
      const y = Math.min(row, window.innerHeight - menu.offsetHeight - 8);
      menu.style.left = Math.max(8, x) + 'px';
      menu.style.top = Math.max(8, y) + 'px';
    };
    position();
    const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(position);
    resize?.observe(menu);
    if (button.closest('[role=menu]')) resize?.observe(button.closest('[role=menu]')!);
    const outside = (event: Event) => {
      if (event.target instanceof Node && !anchor.current?.contains(event.target)) dismiss();
    };
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('focusin', outside);
    window.addEventListener('resize', position);
    window.addEventListener('scroll', position, true);
    if (focusOnOpen.current) {
      menu.querySelector<HTMLButtonElement>('[aria-checked=true], button')?.focus({ preventScroll: true });
      focusOnOpen.current = false;
    }
    return () => {
      resize?.disconnect();
      window.clearTimeout(leave.current);
      document.removeEventListener('pointerdown', outside, true);
      document.removeEventListener('focusin', outside);
      window.removeEventListener('resize', position);
      window.removeEventListener('scroll', position, true);
    };
  }, [open, dismiss]);

  const name = currentOrg ? spaceDisplayName(currentOrg, t('sb.personal')) : t('sb.account');
  const planFor = (org: OrganizationInfo) => billing
    ? (org.id === selected && currentPlan) || planName(org.billing_plan_id ?? org.plan)
    : null;
  return (
    <div ref={anchor} className="ade-workspace-switch"
      onMouseEnter={() => { window.clearTimeout(leave.current); if (inMenu) setOpen(true); }}
      onMouseLeave={() => {
        if (inMenu && !flyout.current?.contains(document.activeElement)) {
          leave.current = window.setTimeout(dismiss, 180);
        }
      }}
      onKeyDown={event => {
        if (!open || (event.key !== 'Escape' && event.key !== 'ArrowLeft') || event.nativeEvent.isComposing) return;
        event.preventDefault();
        event.stopPropagation();
        dismiss();
        trigger.current?.focus();
      }}>
      <button type="button" ref={trigger} aria-haspopup="menu" aria-expanded={open}
        className={inMenu ? 'ade-menu-item ade-workspace-trigger' : 'ade-workspace-trigger'}
        role={inMenu ? 'menuitem' : undefined} aria-label={t('settings.switch')} title={name}
        onClick={event => {
          focusOnOpen.current = event.detail === 0;
          setOpen(inMenu || !open);
        }}
        onKeyDown={event => {
          if (!['ArrowRight', 'Enter', ' '].includes(event.key)) return;
          event.preventDefault();
          if (open) flyout.current?.querySelector<HTMLButtonElement>('button')?.focus();
          else { focusOnOpen.current = true; setOpen(true); }
        }}>
        {inMenu && currentOrg && <WorkspaceMark org={currentOrg} />}
        <span className="ade-settings-clip">{name}</span>
        {inMenu && currentOrg && planFor(currentOrg) && <small>{planFor(currentOrg)}</small>}
        <ChevronsUpDown size={14} strokeWidth={1.6} />
      </button>
      {open && <AdeMenu ref={flyout} className="ade-workspace-flyout" label={t('settings.switch')}
        onKeyDown={event => {
          if (event.key !== 'Escape' && event.key !== 'ArrowLeft') event.stopPropagation();
        }}>
        {orgs.map(org => {
          const label = spaceDisplayName(org, t('sb.personal'));
          return <button key={org.id} type="button" role="menuitemradio" aria-label={label}
            aria-checked={selected === org.id} className="ade-menu-item" onClick={() => select(org.id)}>
            <WorkspaceMark org={org} />
            <span className="ade-settings-clip" title={label}>{label}</span>
            <small>{planFor(org)}</small>
            <span className="ade-workspace-check">{selected === org.id && <Check size={14} />}</span>
          </button>;
        })}
        <NewOrganization select={select} />
      </AdeMenu>}
    </div>
  );
}
