import type { ReactNode } from 'react';
import { useDirectoryStatus } from '@/contexts/Deployment';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeI18n } from '../i18n';

const messages = {
  disabled: 'sb.computersDisabled',
  unavailable: 'sb.discoveryUnavailable',
  stale: 'sb.discoveryStale',
} as const;

/** Only a confirmed directory can say that an account has no computers. */
export function DirectoryNotice({ children }: { children?: ReactNode }) {
  const { state, checking, retry } = useDirectoryStatus();
  const { t } = useAdeI18n();
  if (state === 'loading') return null;
  if (state === 'ready') return children ?? null;
  return (
    <div className="ade-sidebar-empty" role="status" aria-busy={checking}>
      <span>{t(messages[state])}</span>
      {state !== 'disabled' && (
        <button type="button" className="ade-inline-link" disabled={checking} onClick={retry}>
          {t('retry')}
        </button>
      )}
    </div>
  );
}

// One failed inventory must neither hide the other nor silently disappear.
// When no rows exist the Cloud error already has a full empty-state action.
export function DirectoryRetry() {
  const { t } = useAdeI18n();
  const { personalComputersFailed, machinesError, machineRows, refreshMachines } = useAdeRuntime();
  const cloudFailed = machinesError && machineRows.length > 0;
  if (!personalComputersFailed && !cloudFailed) return null;
  return (
    <button type="button" className="ade-device-retry" onClick={() => void refreshMachines()}>
      {t(personalComputersFailed ? 'device.retry' : 'sb.cloudRetry')}
    </button>
  );
}
