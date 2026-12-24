import { useEffect, useRef, useState } from 'react';
import { ChevronRight, MoreHorizontal, Plus, Search, SquarePen } from 'lucide-react';
import { AdeSidebarSkeleton } from '../loading/AdeLoadingMark';
import { HostAgentMark } from '../agentMarks';
import { useAdeI18n } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeMenuDismiss } from '../menu/AdeMenu';
import type { HostWorkspace } from './navigation';
import { warmChat } from './useHostRuns';
import { OfflineSidebar } from './HostNotice';

const systemIcon = { darwin: 'apple', win32: 'win', linux: 'linux' };

function MachineMenu({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { library, refreshMachines } = useAdeRuntime();
  const offline = workspace.host.status === 'offline';
  const [open, toggle] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  useAdeMenuDismiss({ rootRef, open, onDismiss: () => toggle(false), autoFocus: false });
  return <div className="po-host-menu" ref={rootRef}>
    <button className="ade-row-icon-btn" aria-label={t('sb.more')} aria-expanded={open} onClick={() => toggle(!open)}>
      <MoreHorizontal size={15} />
    </button>
    {open && <div className="po-host-actions" role="menu">
      {(['files', 'screen'] as const).map(target => (
        <button key={target} className="ade-menu-item" role="menuitem" onClick={() => {
          workspace.reveal(target);
          toggle(false);
        }}>{t(`device.${target}`)}</button>
      ))}
      <button className="ade-menu-item" role="menuitem" onClick={() => {
        if (offline) void refreshMachines();
        else if (workspace.client) workspace.refresh();
        else workspace.reconnect();
        toggle(false);
      }}>{t(offline ? 'device.refreshStatus' : 'device.refresh')}</button>
      {workspace.client && <button className="ade-menu-item" role="menuitem" onClick={() => {
        workspace.refreshProviders();
        toggle(false);
      }}>{t('device.refreshModels')}</button>}
      <button className="ade-menu-item" role="menuitem" onClick={() => {
        toggle(false);
        library.setSidebarCollapsed(true);
      }}>{t('sb.hide')}</button>
    </div>}
  </div>;
}

export function PersonalSidebar({ workspace }: { workspace: HostWorkspace }) {
  const { t } = useAdeI18n();
  const { searchRequestTick } = useAdeRuntime();
  const { selected, select, directory, host, providers } = workspace;
  const hover = useRef<ReturnType<typeof setTimeout>>();
  const cancelWarm = () => clearTimeout(hover.current);
  useEffect(() => () => clearTimeout(hover.current), [workspace.client]);
  const prepare = (id: string) => {
    cancelWarm();
    const { client } = workspace;
    if (!client || workspace.reconnecting || selected?.id === id) return;
    hover.current = setTimeout(() => warmChat(client, id), 120);
  };
  const [folded, fold] = useState<Set<string>>(new Set());
  const [query, search] = useState<string | null>(null);
  const groups = directory?.projects.length ? directory.projects : [{ id: '', name: t('sb.chats') }];
  const loading = host.status === 'loading';
  const offline = host.status === 'offline';
  const newChat = () => { select({ id: '' }); search(null); };
  useEffect(() => { if (searchRequestTick) search(''); }, [searchRequestTick]);
  const heading = (
    <div className="ade-chosen-header po-host-heading" data-offline={offline || undefined}>
      <div className="ade-chosen-header-lead">
        <span aria-hidden className="po-host-system" style={{ maskImage: `url(/icons/os-${systemIcon[host.platform]}.svg)` }} />
        <strong title={host.name}>{host.name}</strong>
        {!loading && <MachineMenu workspace={workspace} />}
      </div>
      <div className="ade-chosen-header-trail">
        <button className="ade-row-icon-btn" aria-label={t('newChat')} title={t('newChat')}
          disabled={loading || offline} onClick={newChat}><SquarePen size={15} /></button>
      </div>
    </div>
  );
  if (offline) return <>
    {heading}
    <OfflineSidebar host={host} folderId={workspace.folder?.id} sessions={workspace.offlineSessions} />
  </>;
  return <>
    {heading}
    {query !== null && <div className="ade-sidebar-search">
      <Search size={14} />
      <input className="ade-sidebar-search-input" autoFocus placeholder={t('search')} aria-label={t('search')}
        value={query} onChange={event => search(event.target.value)}
        onKeyDown={event => { if (event.key === 'Escape') search(null); }} />
    </div>}
    <div className="ade-sidebar-scroll po-host-list">
      {loading || (!directory && !workspace.listError && !workspace.error && host.status === 'online' && workspace.folder)
        ? <AdeSidebarSkeleton /> : groups.map((group, index) => {
        const rows = directory?.sessions.filter(row => !group.id || row.projectId === group.id) ?? [];
        const matches = rows.filter(row => !query || row.title?.toLowerCase().includes(query.toLowerCase()));
        const closed = folded.has(group.id) && !query;
        return <section key={group.id}>
          <div className="po-host-group">
            <button aria-expanded={!closed} onClick={() => {
              const next = new Set(folded);
              if (closed) next.delete(group.id);
              else next.add(group.id);
              fold(next);
            }}>
              <ChevronRight size={15} /><span>{group.name || t('sb.chats')}</span>
              {!!rows.length && <small>{rows.length}</small>}
            </button>
            {index === 0 && <>
              <button className="ade-row-icon-btn" aria-label={t('newChat')} title={t('newChat')} onClick={newChat}><Plus size={14} /></button>
              <button className="ade-row-icon-btn" aria-label={t('sb.search')} title={t('sb.search')}
                onClick={() => search(query === null ? '' : null)}><Search size={14} /></button>
            </>}
          </div>
          {!closed && matches.map(row => <button key={row.id} className="ade-card-row" title={row.title}
            onPointerEnter={event => { if (event.pointerType === 'mouse') prepare(row.id); }}
            onPointerLeave={cancelWarm} onPointerDown={cancelWarm}
            onFocus={event => { if (event.target.matches(':focus-visible')) prepare(row.id); }} onBlur={cancelWarm}
            data-selected={row.id === selected?.id} aria-pressed={row.id === selected?.id} onClick={() => select(row)}>
            <HostAgentMark id={providers.find(item => item.id === row.providerId)?.iconKey || row.providerId} />
            <span className="ade-card-title">{row.title || t('device.new')}</span>
          </button>)}
        </section>;
      })}
    </div>
  </>;
}
