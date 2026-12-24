import { useEffect, useRef, useState } from 'react';
import { ChevronRight, Plus, Search } from 'lucide-react';
import { AdeSidebarSkeleton } from '../loading/AdeLoadingMark';
import { DisclosureReveal } from '../motion/motionPrimitives';
import { HostAgentMark } from '../agentMarks';
import { useAdeI18n } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import type { ContextMenuState } from '../sidebar/sidebarHelpers';
import type { HostWorkspace } from './navigation';
import { warmChat } from './useHostRuns';
import { OfflineSidebar } from './HostNotice';
import { ComputerHeader } from '../sidebar/ComputerHeader';

export function PersonalSidebar({ workspace, openMenu, onOpenMenu }: {
  workspace: HostWorkspace;
  openMenu: ContextMenuState;
  onOpenMenu: (menu: ContextMenuState) => void;
}) {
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
  const lastSearch = useRef(searchRequestTick);
  useEffect(() => {
    if (!offline && lastSearch.current !== searchRequestTick) search('');
    lastSearch.current = searchRequestTick;
  }, [searchRequestTick, offline]);
  const heading = <ComputerHeader name={host.name} platform={host.platform} offline={offline}
    more={loading ? undefined : {
      target: { kind: 'host', registrationId: host.registrationId }, open: openMenu, onToggle: onOpenMenu,
    }}
    onNewChat={loading || offline ? undefined : newChat} />;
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
              <ChevronRight className="ade-space-chevron" size={15} aria-hidden="true" /><span>{group.name || t('sb.chats')}</span>
              {!!rows.length && <small>{rows.length}</small>}
            </button>
            {index === 0 && (
              <button type="button" className="ade-row-icon-btn po-host-group-add"
                aria-label={t('newChat')} title={t('newChat')} onClick={newChat}>
                <Plus size={14} />
              </button>
            )}
          </div>
          <DisclosureReveal open={!closed} suspendAnimation={query !== null}>
            {matches.map(row => <button key={row.id} className="ade-card-row" title={row.title}
              onPointerEnter={event => { if (event.pointerType === 'mouse') prepare(row.id); }}
              onPointerLeave={cancelWarm} onPointerDown={cancelWarm}
              onFocus={event => { if (event.target.matches(':focus-visible')) prepare(row.id); }} onBlur={cancelWarm}
              data-selected={row.id === selected?.id} aria-pressed={row.id === selected?.id} onClick={() => select(row)}>
              <HostAgentMark id={providers.find(item => item.id === row.providerId)?.iconKey || row.providerId} />
              <span className="ade-card-title">{row.title || t('device.new')}</span>
            </button>)}
          </DisclosureReveal>
        </section>;
      })}
    </div>
  </>;
}
