'use client';

import { useId, useRef } from 'react';
import { CreditCard, LogOut, Settings, UserPlus, Users } from 'lucide-react';
import { useOrganization } from '@/contexts/OrganizationContext';
import { useAdeI18n } from '../i18n';
import { AdeMenu, useAdeMenuDismiss } from '../menu/AdeMenu';
import { useAdeRuntime, type SettingsTab } from '../store/adeRuntime';
import { spaceDisplayName } from '../store/machineCatalog';
import { AccountAvatar, WorkspaceSwitcher } from './WorkspaceSwitcher';
import { PlanDetails, useWorkspacePlan } from './Plan';

function useMemberCount() {
  const { currentOrg: org, userId } = useAdeRuntime();
  const roster = useOrganization({ includeMembers: !!org && org.member_count == null });
  const ready = org && roster.currentOrg?.id === org.id && !roster.isMembersLoading &&
    !roster.membersError && roster.members?.some(member => member.user_id === userId);
  return org?.member_count ?? (ready ? roster.members.length : null);
}

function AccountMenu({ dismiss, compact }: { dismiss: () => void; compact: boolean }) {
  const { t } = useAdeI18n();
  const { currentOrg: org, userEmail, signOut, openSettings } = useAdeRuntime();
  const { plan, title, visible } = useWorkspacePlan(true);
  const open = (tab: SettingsTab) => { dismiss(); openSettings(tab); };
  const count = useMemberCount();
  const emailId = useId();
  const manage = org?.role === 'owner' || (!org?.role && org?.can_manage_space);
  const People = manage ? UserPlus : Users;
  return (
    <AdeMenu className="ade-account-popover" label={t('sb.account')}>
      <WorkspaceSwitcher inMenu onSelect={dismiss} currentPlan={title} />
      {plan && <PlanDetails plan={plan} manage={() => open('plan')} />}
      {(org || compact) && <div className="ade-usage-divider" />}
      {compact && <button type="button" role="menuitem" className="ade-menu-item" onClick={() => open('general')}>
        <Settings size={16} /><span>{t('settings')}</span>
      </button>}
      {visible && <button type="button" role="menuitem" className="ade-menu-item" onClick={() => open('plan')}>
        <CreditCard size={16} /><span>{t('settings.plan')}</span>
      </button>}
      {org && <button className="ade-menu-item" type="button" role="menuitem" onClick={() => open('members')}>
        <People size={16} /><span>{t(manage ? 'settings.invite' : 'settings.nav.members')}</span>
        {typeof count === 'number' && <small>{count === 1 ? t('settings.member') : t('settings.members', { count })}</small>}
      </button>}
      <div className="ade-usage-divider" />
      <button type="button" role="menuitem" className="ade-menu-item" aria-label={t('signOut')}
        aria-describedby={userEmail ? emailId : undefined} onClick={() => { dismiss(); void signOut(); }}>
        <LogOut size={16} /><span>{t('signOut')}</span>
        {userEmail && <small id={emailId} title={userEmail} className="ade-settings-clip">{userEmail}</small>}
      </button>
    </AdeMenu>
  );
}

export function SidebarAccountFooter({ accountMenuOpen, onToggleMenu, onCloseMenu, compact = false }: {
  accountMenuOpen: boolean;
  onToggleMenu: () => void;
  onCloseMenu: () => void;
  compact?: boolean;
}) {
  const { t } = useAdeI18n();
  const { currentOrg, openSettings, userId, dark } = useAdeRuntime();
  const footerRef = useRef<HTMLDivElement>(null);
  useAdeMenuDismiss({ rootRef: footerRef, open: accountMenuOpen, onDismiss: onCloseMenu });
  const label = currentOrg ? spaceDisplayName(currentOrg, t('sb.personal')) : t('sb.account');
  return (
    <div ref={footerRef} className="ade-sidebar-footer" data-compact={compact || undefined} data-settings-dark={dark}>
      <button type="button" className="ade-account-footer-btn" aria-haspopup="menu" aria-expanded={accountMenuOpen}
        aria-label={label} title={label} onClick={onToggleMenu}>
        <AccountAvatar />
      </button>
      {!compact && <button type="button" className="ade-chrome-toggle-btn" aria-label={t('sb.accountSettings')}
        title={t('settings')} onClick={() => { onCloseMenu(); openSettings('general'); }}>
        <Settings size={15} strokeWidth={1.7} />
      </button>}
      {accountMenuOpen && <AccountMenu key={userId} compact={compact} dismiss={onCloseMenu} />}
    </div>
  );
}
