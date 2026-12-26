import { useEffect, useMemo, useRef } from 'react';
import { AdeSidebarSkeleton } from '../loading/AdeLoadingMark';
import { ProviderMark } from '../agentMarks';
import { useAdeI18n } from '../i18n';
import { SessionGroup, SessionRow, TwoLineBody } from '../sidebar/SessionList';
import type { PersonalWorkspaceState } from './navigation';
import type { Chat, Directory } from '@/client/application/personal/directory';
import { warmChat } from './usePersonalRuns';
import { OfflineSidebar } from './PersonalNotice';

function directoryGroups(directory?: Directory) {
  const projects = directory?.projects.length ? directory.projects : [{ id: '', name: '' }];
  const rows = new Map<string, Chat[]>();
  for (const project of projects) rows.set(project.id, []);
  for (const row of directory?.sessions ?? []) {
    rows.get(directory?.projects.length ? row.projectId ?? '' : '')?.push(row);
  }
  return projects.map(project => ({
    ...project,
    // Server submit has no project parameter. Only the default destination can accept a chat.
    canCreate: project.kind === 'chats' || (projects.length === 1 && project.kind !== 'custom'),
    rows: rows.get(project.id)!,
  }));
}

function SessionLabel({ row, provider, twoLine, compact }: {
  row: Chat; provider?: string; twoLine?: boolean; compact?: boolean;
}) {
  const { t } = useAdeI18n();
  const title = <span className="ade-card-title">{row.title || t('device.new')}</span>;
  if (twoLine) return <TwoLineBody providers={[provider]} compact={!!compact} titleSlot={title}
    updatedAt={row.updatedAt ? Date.parse(row.updatedAt) : undefined} />;
  return <><ProviderMark id={provider} />{title}</>;
}

export function PersonalSessions({ workspace, query, onNewChat, twoLine, compact }: {
  twoLine?: boolean; compact?: boolean;
  workspace: PersonalWorkspaceState; query: string; onNewChat?: () => void;
}) {
  const { t } = useAdeI18n();
  const { selected, select, directory, computer, providers } = workspace;
  const groups = useMemo(() => directoryGroups(directory), [directory]);
  const icons = useMemo(() => new Map(providers.map(item => [item.id, item.iconKey])), [providers]);
  const hover = useRef<ReturnType<typeof setTimeout>>();
  const cancelWarm = () => clearTimeout(hover.current);
  useEffect(() => () => clearTimeout(hover.current), [workspace.client]);
  const prepare = (id: string) => {
    cancelWarm();
    const { client } = workspace;
    if (!client || workspace.reconnecting || selected?.id === id) return;
    hover.current = setTimeout(() => warmChat(client, id), 120);
  };
  if (computer.status === 'offline') return <OfflineSidebar computer={computer} folderId={workspace.folder?.id}
    sessions={workspace.offlineSessions} />;
  if (computer.status === 'loading' || (!directory && !workspace.listError && !workspace.error
    && computer.status === 'online' && workspace.folder)) return <AdeSidebarSkeleton />;

  const matches = !query ? groups : groups.map(group => ({
    ...group, rows: group.rows.filter(row => row.title?.toLowerCase().includes(query)),
  }));
  const empty = query && !matches.some(group => group.rows.length);
  return <>{matches.map(group => <SessionGroup key={group.id} name={group.name || t('sb.chats')}
    count={group.rows.length} searching={!!query} onNewChat={group.canCreate ? onNewChat : undefined}>
    {group.rows.map(row => <SessionRow key={row.id} title={row.title} onPrepare={() => prepare(row.id)}
      data-style={twoLine ? 'two-line' : 'standard'} data-compact={twoLine && compact || undefined}
      cancelPrepare={cancelWarm} selected={row.id === selected?.id} onSelect={() => select(row)}>
      <SessionLabel row={row} provider={row.providerId && (icons.get(row.providerId) || row.providerId)}
        twoLine={twoLine} compact={compact} />
    </SessionRow>)}
  </SessionGroup>)}
    {empty && <div className="ade-sidebar-empty">{t('sb.noMatches')}</div>}
  </>;
}
