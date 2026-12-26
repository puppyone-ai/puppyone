import { PersonalComputerMark } from '../computer/PersonalComputer';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { lastOnlineTime, type PersonalComputerRow } from '@/client/application/computers';
import type { Chat } from '@/client/application/personal/directory';
import { SessionRow } from '../sidebar/SessionList';
import { ProviderMark } from '../agentMarks';

export function OfflineSidebar({ host, folderId, sessions }: {
  host: PersonalComputerRow; folderId?: string; sessions?: Chat[];
}) {
  const { t, lang } = useAdeI18n();
  const time = host.lastSeenAt == null ? undefined : lastOnlineTime(lang, host.lastSeenAt, Date.now());
  const folders = [...host.folders].sort((a, b) =>
    Number(!!b.home) - Number(!!a.home) || a.name.localeCompare(b.name, lang));
  return <>
    <div className="po-server-presence">
      {t('device.offline')}{time && ' · ' + t('device.lastSeen', { time })}
    </div>
    {folders.map(folder => <div key={folder.id}>
      {!folder.home && <div className="po-server-path">
        <span title={folder.name}>{folder.name}</span>
        {!folder.agent && <small>{t('device.filesOnly')}</small>}
      </div>}
      {folder.agent && folder.id === folderId && sessions?.map(chat =>
        <SessionRow key={chat.id}>
          <ProviderMark id={chat.providerId} />
          <span className="ade-card-title">{chat.title || t('device.new')}</span>
        </SessionRow>)}
    </div>)}
  </>;
}

type Notice = { host: PersonalComputerRow } & (
  | { reason?: undefined }
  | { reason: AdeMessageKey; retry: () => void }
);

export function PersonalNotice(props: Notice) {
  const { t } = useAdeI18n();
  const { host } = props;
  return <div className="personal-center po-server-notice" role="status">
    <PersonalComputerMark host={host} size={44} inkOverride="var(--po-text-subtle)" />
    {props.reason ? <>
      <strong title={host.name}>{host.name}</strong>
      <span className="po-server-reason">{t(props.reason)}</span>
      <button type="button" className="ade-btn ade-btn-secondary" onClick={props.retry}>{t('device.again')}</button>
    </> : <span>{t('device.computerOffline', { host: host.name })}</span>}
  </div>;
}
