'use client';

import { useLayoutEffect, useRef, type KeyboardEvent, type ReactNode } from 'react';
import { Bot, ChevronDown, ChevronRight, CreditCard, Laptop, Plug, Settings, Sun, Users, X } from 'lucide-react';
import UserMenuPanel from '@/components/UserMenuPanel';
import { setAdeLanguage, setLeftSidebarLayout, useWorkspacePreferences, type AdeLanguage } from '@/lib/workspacePreferences';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { isComposingKey } from '../keys';
import { PuppyOneMark } from '../sidebar/SidebarChrome';
import { useAdeRuntime, type SettingsTab } from '../store/adeRuntime';
import { ADE_DRAWER_WIDTH, GRID_SIDEBAR_WIDTH } from '../store/libraryPersistence';
import { Computers } from './Computers';
import { AgentSettings } from './AgentSettings';
import { Members } from './Members';
import { PlanPage, useWorkspacePlan } from './Plan';
import { AccountAvatar, WorkspaceSwitcher } from './WorkspaceSwitcher';

const titles: Record<SettingsTab, AdeMessageKey> = {
  general: 'settings.general', appearance: 'sb.appearance', computers: 'settings.nav.computers',
  agents: 'settings.nav.agents', models: 'settings.nav.models', plan: 'settings.plan',
  members: 'settings.nav.members', account: 'sb.account', experimental: 'settings.experimental',
  integrations: 'settings.integrations', about: 'settings.about',
};
const groups = [
  [['general', Settings], ['appearance', Sun]],
  [['computers', Laptop], ['agents', Bot], ['models', Plug]],
] as const;
const extras = ['integrations', 'experimental', 'about'] as const;

function General() {
  const { library, openSettings } = useAdeRuntime();
  const { adeLanguage } = useWorkspacePreferences();
  const languages = { en: 'English', zh: '简体中文' };
  const { t } = useAdeI18n();
  return (
    <section className="ade-settings-details">
      <div className="ade-setting-line">
        <span>{t('settings.language')}</span>
        <label className="ade-settings-dropdown">
          {adeLanguage === 'system' ? t('settings.system') : languages[adeLanguage]}
          <ChevronDown size={14} />
          <select aria-label={t('settings.language')} value={adeLanguage}
            onChange={event => setAdeLanguage(event.target.value as AdeLanguage)}>
            <option value="system">{t('settings.system')}</option>
            <option value="en">English</option>
            <option value="zh">简体中文</option>
          </select>
        </label>
      </div>
      <button type="button" className="ade-setting-line" onClick={() => {
        setLeftSidebarLayout('computer_grid');
        library.setSidebarWidth(GRID_SIDEBAR_WIDTH);
        library.setDrawerWidth(ADE_DRAWER_WIDTH);
        library.setSidebarCollapsed(false);
      }}>{t('settings.layout')}</button>
      {extras.map(id => (
        <button key={id} type="button" className="ade-setting-line" onClick={() => openSettings(id)}>
          <span>{t(titles[id])}</span><ChevronRight size={15} />
        </button>
      ))}
    </section>
  );
}

export function WorkspaceSettings({ tab, close, chatIntegration }: {
  tab: SettingsTab;
  close: () => void;
  chatIntegration: ReactNode;
}) {
  const { t } = useAdeI18n();
  const { dark, openSettings, userId, currentOrg } = useAdeRuntime();
  const panel = useRef<HTMLDivElement>(null);
  const plan = useWorkspacePlan(tab === 'plan');
  const scope = JSON.stringify([userId, currentOrg?.id]);
  const active = tab === 'about' || tab === 'integrations' || tab === 'experimental' ? 'general' : tab;

  useLayoutEffect(() => {
    const previous = document.activeElement;
    panel.current?.focus({ preventScroll: true });
    return () => {
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus({ preventScroll: true });
    };
  }, []);
  useLayoutEffect(() => {
    if (!panel.current?.contains(document.activeElement)) panel.current?.focus({ preventScroll: true });
  }, [scope, tab]);

  function onKey(event: KeyboardEvent<HTMLDivElement>) {
    if (event.defaultPrevented || isComposingKey(event.nativeEvent)) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === 'Tab') {
      const items = Array.from(event.currentTarget.querySelectorAll<HTMLElement>(
        'button:enabled, input:enabled, select:enabled, a[href], textarea:enabled, [tabindex="0"]',
      )).filter(node => node.getClientRects().length);
      const first = items[0];
      const last = items.at(-1);
      if (document.activeElement === (event.shiftKey ? first : last) ||
          (document.activeElement === panel.current && event.shiftKey)) {
        event.preventDefault();
        (event.shiftKey ? last : first)?.focus();
      }
    }
  }

  function nav(id: SettingsTab, mark: ReactNode, trailing?: string | null) {
    return <button type="button" key={id} className="ade-workspace-nav-row"
      aria-current={active === id ? 'page' : undefined} onClick={() => openSettings(id)}>
      {mark}<span className="ade-settings-clip">{t(titles[id])}</span>
      {trailing && <small>{trailing}</small>}
    </button>;
  }

  function content() {
    switch (tab) {
      case 'general': return <General />;
      case 'computers': return <Computers />;
      case 'agents': case 'models': return <AgentSettings models={tab === 'models'} />;
      case 'plan': return <PlanPage state={plan} />;
      case 'members': return <Members />;
      default: return <UserMenuPanel embedded isOpen initialTab={tab} onClose={close} chatIntegration={chatIntegration} />;
    }
  }

  return (
    <div className="ade-settings-overlay" data-settings-dark={dark}
      onMouseDown={event => { if (event.target === event.currentTarget) close(); }}>
      <div role="dialog" aria-modal="true" aria-label={t('settings')} ref={panel} tabIndex={-1}
        className="ade-workspace-settings" onKeyDown={onKey}>
        <nav aria-label={t('settings')} className="ade-settings-nav">
          <header><PuppyOneMark /><b>PuppyOne</b><small>{t('settings')}</small></header>
          <div className="ade-settings-navigation">
            {groups.map((group, i) => <div key={i} className="ade-settings-group">
              {group.map(([id, Icon]) => nav(id, <Icon size={16} />))}
            </div>)}
            {currentOrg && <div className="ade-settings-group ade-settings-workspace">
              <WorkspaceSwitcher key={scope} currentPlan={plan.title} />
              {plan.visible && nav('plan', <CreditCard size={16} />, plan.title)}
              {nav('members', <Users size={16} />)}
            </div>}
          </div>
          {nav('account', <AccountAvatar />)}
        </nav>
        <div className="ade-settings-body" key={tab}>
          <h2>{t(titles[tab])}</h2>
          <div key={scope}>{content()}</div>
        </div>
        <button type="button" className="ade-settings-close" aria-label={t('close')} onClick={close}>
          <X size={15} strokeWidth={1.8} />
        </button>
      </div>
    </div>
  );
}
