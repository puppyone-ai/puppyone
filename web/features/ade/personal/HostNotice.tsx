import { PersonalComputerMark } from '../computer/PersonalComputer';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { lastOnlineTime, type PersonalHost } from '../store/personalHosts';
import type { Chat } from './directory';
import { HostAgentMark } from '../agentMarks';

export function OfflineSidebar({ host, folderId, sessions }: {
  host: PersonalHost; folderId?: string; sessions?: Chat[];
}) {
  const { t, lang } = useAdeI18n();
  const time = host.lastSeenAt == null ? undefined : lastOnlineTime(lang, host.lastSeenAt, Date.now());
  const folders = [...host.folders].sort((a, b) =>
    Number(!!b.home) - Number(!!a.home) || a.name.localeCompare(b.name, lang));
  return <div className="ade-sidebar-scroll po-host-list">
    <div className="po-host-presence">
      {t('device.offline')}{time && ' · ' + t('device.lastSeen', { time })}
    </div>
    {folders.map(folder => <div key={folder.id}>
      {!folder.home && <div className="po-host-group po-host-path">
        <span title={folder.name}>{folder.name}</span>
        {!folder.agent && <small>{t('device.filesOnly')}</small>}
      </div>}
      {folder.agent && folder.id === folderId && sessions?.map(chat =>
        <div key={chat.id} className="ade-card-row" aria-disabled="true">
          <HostAgentMark id={chat.providerId} />
          <span className="ade-card-title">{chat.title || t('device.new')}</span>
        </div>)}
    </div>)}
  </div>;
}

type Notice = { host: PersonalHost } & (
  | { reason?: undefined }
  | { reason: AdeMessageKey; retry: () => void }
);

export function HostNotice(props: Notice) {
  const { t } = useAdeI18n();
  const { host } = props;
  return <div className="personal-center po-host-notice" role="status">
    <PersonalComputerMark host={host} size={44} inkOverride="var(--po-text-subtle)" />
    {props.reason ? <>
      <strong title={host.name}>{host.name}</strong>
      <span className="po-host-reason">{t(props.reason)}</span>
      <button type="button" className="ade-btn ade-btn-secondary" onClick={props.retry}>{t('device.again')}</button>
    </> : <span>{t('device.computerOffline', { host: host.name })}</span>}
  </div>;
}
