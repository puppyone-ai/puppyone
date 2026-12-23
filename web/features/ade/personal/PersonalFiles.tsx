import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronLeft, ChevronRight, RotateCw } from 'lucide-react';
import { entryToNodeInfo, type NodeInfo } from '@/lib/contentTreeApi';
import { useWorkspacePreferences } from '@/lib/workspacePreferences';
import { DrawerBreadcrumbBar } from '../drawer/DrawerFilesExtras';
import { FilesBody, FilesSubbar } from '../drawer/DrawerFilesViews';
import { sortFileNodes } from '../drawer/drawerFilesOps';
import { useAdeI18n } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { HostSkeleton } from './HostSkeleton';
import { HostReads } from './hostResources';
import { PersonalMarkdown } from './PersonalMarkdown';
import type { HostConnection } from './connection';

type Entry = { name: string; size: number; kind: 'file' | 'directory'; modified_ns?: string };
type Listing = { entries: Entry[]; incomplete?: boolean };
const limit = 2 * 1024 * 1024;
const ignore = () => {};

// Only the signed folder channel can resolve personal paths. The shared views
// get display metadata, never a cloud project ID or file mutation callbacks.
async function readFolder(client: HostConnection, path: string) {
  const result = await client.files<Listing>({ action: 'list', path });
  if (!Array.isArray(result.entries)) throw new Error('invalid_listing');
  const entries = sortFileNodes(result.entries.map(item => {
    if (!item.name || item.name === '.' || item.name === '..' || item.name.includes('/')) {
      throw new Error('invalid_entry');
    }
    const modified = new Date(Number(item.modified_ns) / 1e6);
    return entryToNodeInfo({
      name: item.name, path: path ? path + '/' + item.name : item.name,
      type: item.kind === 'directory' ? 'folder' : 'file',
      size_bytes: item.size, mime_type: null, children_count: null, content_hash: null,
      updated_at: modified.getTime() > 0 ? modified.toISOString() : '',
    }, '');
  }));
  return { entries, incomplete: result.incomplete };
}

function Preview({ file, client, rootName, revision, onBack, onNavigate }: {
  file: NodeInfo; client: HostConnection; rootName: string; revision: number;
  onBack: () => void; onNavigate: (path: string) => void;
}) {
  const { t } = useAdeI18n();
  const [text, show] = useState<string>();
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  const segments = file.path.split('/');
  const crumbs = [{ label: rootName, path: '', current: false }, ...segments.map((label, i) => ({
    label, path: segments.slice(0, i + 1).join('/'), current: i === segments.length - 1,
  }))];
  useEffect(() => {
    if (file.size_bytes > limit) { fail(true); return; }
    let live = true;
    fail(false);
    show(undefined);
    void client.files<{ content_base64: string }>({ action: 'read', path: file.path }).then(result => {
      if (!live) return;
      const raw = atob(result.content_base64);
      if (raw.length > limit || raw.includes('\0')) throw new Error();
      show(new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(raw, ch => ch.charCodeAt(0))));
    }).catch(() => { if (live) fail(true); });
    return () => { live = false; };
  }, [file, client, attempt, revision]);
  return <div className="ade-preview-pane">
    <div className="ade-drawer-subbar">
      <button className="ade-subbar-icon-btn" aria-label={t('dr.backToFiles')} onClick={onBack}>
        <ChevronLeft size={15} strokeWidth={1.5} />
      </button>
      <button className="ade-subbar-icon-btn" aria-label={t('dr.forward')} disabled>
        <ChevronRight size={15} strokeWidth={1.5} />
      </button>
      <DrawerBreadcrumbBar crumbs={crumbs} onNavigate={onNavigate} />
      <button className="ade-subbar-icon-btn" aria-label={t('dr.refresh')} onClick={() => retry(n => n + 1)}>
        <RotateCw size={14} />
      </button>
    </div>
    <div className="personal-scroll">
      <article>
        {failed && t('device.preview')}
        {!failed && text === undefined && <HostSkeleton kind="preview" />}
        {text !== undefined && (/\.(?:md|mdx|markdown)$/i.test(file.path)
          ? <PersonalMarkdown text={text} /> : <pre>{text}</pre>)}
      </article>
    </div>
  </div>;
}

function useDirectory(client: HostConnection, path: string, revision: number) {
  const { cache, load } = useMemo(() => ({
    cache: new HostReads<Awaited<ReturnType<typeof readFolder>>>(12),
    load: (dir: string) => readFolder(client, dir),
  }), [client]);
  const [loaded, show] = useState<{ path: string; result: Awaited<ReturnType<typeof readFolder>> }>();
  const listing = loaded?.path === path ? loaded.result : cache.peek(path);
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let live = true;
    fail(false);
    void cache.read(path, () => load(path), revision > 0 || attempt > 0).then(result => {
      if (live) show({ path, result });
    }).catch(() => { if (live) fail(true); });
    return () => { live = false; };
  }, [path, cache, load, revision, attempt]);
  const listChildren = useCallback(async (dir: string) => (await readFolder(client, dir)).entries, [client]);
  return { listing, failed, listChildren, refresh: () => retry(n => n + 1) };
}

export function PersonalFiles({ client, rootName, revision, file, select, query, search }: {
  file?: NodeInfo; select: (file?: NodeInfo) => void;
  query: string | null; search: (query: string | null) => void;
  client: HostConnection; rootName: string; revision: number;
}) {
  const { t } = useAdeI18n();
  const { libraryState, dark } = useAdeRuntime();
  const { adeShowHiddenFiles } = useWorkspacePreferences();
  const { filesView } = libraryState.drawer;
  const [history, visit] = useState({ paths: [''], index: 0 });
  const path = history.paths[history.index];
  const searchRef = useRef<HTMLInputElement>(null);
  const { listing, failed, listChildren, refresh } = useDirectory(client, path, revision);
  const term = query?.trim().toLowerCase() || '';
  const entries = useMemo(() => (listing?.entries ?? []).filter(row =>
    (adeShowHiddenFiles || !row.name.startsWith('.')) && row.name.toLowerCase().includes(term)
  ), [listing, adeShowHiddenFiles, term]);
  const navigate = (next: string) => {
    search(null);
    select(undefined);
    if (next !== path) visit({ paths: [...history.paths.slice(0, history.index + 1), next], index: history.index + 1 });
  };
  const move = (delta: number) => { search(null); visit({ ...history, index: history.index + delta }); };
  useEffect(() => { if (query !== null && !file) searchRef.current?.focus(); }, [query, file]);
  return <>
    <div className="ade-files-browser" hidden={!!file}>
      <FilesSubbar searchInHeader rootName={rootName} segments={path ? path.split('/') : []} isOutline={false}
        canBack={history.index > 0} canForward={history.index + 1 < history.paths.length}
        onBack={() => move(-1)} onForward={() => move(1)} onNavigate={navigate}
        searchRef={searchRef} searchOpen={query !== null} searchQuery={query || ''}
        onOpenSearch={() => search('')} onCloseSearch={() => search(null)} onSearchQueryChange={search} />
      <div className="ade-files-scroll" key={path}>
        <FilesBody projectId="" entries={entries} filesView={filesView} dark={dark} canEdit={false}
          loading={!listing && !failed} error={failed ? t('device.readError') : null}
          searchQuery={term} searching={false} identity="personal" revision={revision}
          onRetry={refresh} listChildren={listChildren}
          onOpenNode={node => node.type === 'folder' ? navigate(node.path) : select(node)}
          onNodeContextMenu={ignore} onDropIntoFolder={ignore} onCreateFile={ignore}
          onCreateFolder={ignore} onUploadClick={ignore} />
        {listing?.incomplete && <div className="po-host-partial" role="status">{t('device.partial')}</div>}
      </div>
    </div>
    {file && <Preview file={file} client={client} rootName={rootName} revision={revision}
      onBack={() => select(undefined)} onNavigate={navigate} />}
  </>;
}
