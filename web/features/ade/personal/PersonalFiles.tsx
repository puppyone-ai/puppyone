import { useEffect, useState } from 'react';
import { ArrowUp, FileText, Folder, RotateCw } from 'lucide-react';
import { PersonalMarkdown } from './PersonalMarkdown';
import { useAdeI18n } from '../i18n';
import type { HostConnection } from './connection';

type Entry = { name: string; size: number; kind: 'file' | 'directory' };
type Listing = { entries: Entry[]; incomplete?: boolean };
const limit = 2 * 1024 * 1024;

function Preview({ path, client }: { path: string; client: HostConnection }) {
  const { t } = useAdeI18n();
  const [text, show] = useState<string>();
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let live = true;
    fail(false);
    show(undefined);
    void client.files<{ content_base64: string }>({ action: 'read', path }).then(result => {
      if (!live) return;
      const raw = atob(result.content_base64);
      if (raw.length > limit || raw.includes('\0')) throw new Error();
      show(new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(raw, ch => ch.charCodeAt(0))));
    }).catch(() => { if (live) fail(true); });
    return () => { live = false; };
  }, [path, client, attempt]);
  return <main>
    <div className="personal-title">
      <strong>{path}</strong>
      <button aria-label={t('device.again')} onClick={() => retry(n => n + 1)}><RotateCw size={14} /></button>
    </div>
    <div className="personal-scroll">
      <article>
        {failed && t('device.preview')}
        {!failed && text === undefined && t('device.loading')}
        {text !== undefined && (/\.(?:md|mdx|markdown)$/i.test(path)
          ? <PersonalMarkdown text={text} /> : <pre>{text}</pre>)}
      </article>
    </div>
  </main>;
}

export function PersonalFiles({ client }: { client: HostConnection }) {
  const { t } = useAdeI18n();
  const [path, go] = useState('');
  const [listing, show] = useState<Listing>();
  const [failed, fail] = useState(false);
  const [file, select] = useState<Entry>();
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let live = true;
    fail(false);
    show(undefined);
    void client.files<Listing>({ action: 'list', path }).then(result => {
      if (!live) return;
      if (!Array.isArray(result.entries)) throw new Error();
      show(result);
    }).catch(() => { if (live) fail(true); });
    return () => { live = false; };
  }, [path, client, attempt]);
  const navigate = (next: string) => { select(undefined); go(next); };
  const child = (name: string) => path ? path + '/' + name : name;
  return <>
    <aside>
      <div className="personal-title">
        <button disabled={!path} onClick={() => navigate(path.split('/').slice(0, -1).join('/'))}>
          <ArrowUp size={14} /><span>/{path}</span>
        </button>
        <button aria-label={t('device.again')} onClick={() => retry(n => n + 1)}><RotateCw size={14} /></button>
      </div>
      {failed && <p role="alert">{t('device.readError')}</p>}
      {!failed && !listing && <p>{t('device.loading')}</p>}
      {listing?.incomplete && <p>{t('device.partial')}</p>}
      {listing?.entries.length === 0 && <p>{t('device.emptyDir')}</p>}
      {listing?.entries.map(item => {
        const dir = item.kind === 'directory';
        const Icon = dir ? Folder : FileText;
        return <button key={item.name} aria-pressed={file?.name === item.name}
          onClick={() => dir ? navigate(child(item.name)) : select(item)}>
          <Icon size={15} /><span>{item.name}</span>
        </button>;
      })}
    </aside>
    {file && file.size <= limit ? <Preview key={child(file.name)} path={child(file.name)} client={client} />
      : <main className="personal-center">{t(file ? 'device.preview' : 'device.selectFile')}</main>}
  </>;
}
