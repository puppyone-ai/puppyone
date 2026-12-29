import { useEffect, useMemo } from 'react';
import { useOrganization } from '@/contexts/OrganizationContext';
import { useWorkspacePreferences } from '@/lib/workspacePreferences';
import { ComputerMark } from '../computer/ComputerMark';
import { PersonalComputerMark } from '../computer/PersonalComputer';
import { useAdeI18n } from '../i18n';
import { AdeSidebarSkeleton } from '../loading/AdeLoadingMark';
import { SIDEBAR_RAIL_WIDTH } from '../motion/useAdePanes';
import { useComputerVisibility } from '../store/sidebarComputers';
import { useAdeRuntime } from '../store/adeRuntime';
import { projectIconKey, transientInventoryFailure, type PersonalComputerRow } from '@/client/application/computers';
import { usePersonal } from './navigation';

type Icon = { id: string; name: string };

function readCloudIcons(key: string): Icon[] | null {
  try {
    const cache = JSON.parse(sessionStorage.getItem(key) ?? 'null');
    if (!cache || !Number.isFinite(cache.time) || !Array.isArray(cache.icons)) return null;
    const age = Date.now() - cache.time;
    if (age < 0 || age > 15 * 60_000) return null;
    return cache.icons.filter((icon: Icon) => typeof icon?.name === 'string'
      && typeof icon.id === 'string' && /^[a-zA-Z0-9_-]{1,128}$/.test(icon.id));
  } catch { return null; }
}

// Keep display hints out of the authorized project catalog, route resolver and
// connection pool. A queued choice is resolved against live rows only.
export function useCloudIcons() {
  const { currentOrg, pendingOrgId } = useOrganization();
  const { userId, machines, machinesLoading, machinesError } = useAdeRuntime();
  const org = currentOrg?.id ?? pendingOrgId;
  const key = userId && org ? projectIconKey(userId, org) : null;
  const transient = !!machinesError && transientInventoryFailure(machinesError);
  const unavailable = !machines.length && transient;
  const pending = machinesLoading || transient;
  const cached = useMemo(() => key && pending ? readCloudIcons(key) : null, [key, pending]);
  const icons = useMemo(() => machines.map(({ id, name }) => ({ id, name })), [machines]);
  useEffect(() => {
    if (!key || pending) return;
    try {
      if (!currentOrg || machinesError) return sessionStorage.removeItem(key);
      sessionStorage.setItem(key, JSON.stringify({ time: Date.now(), icons }));
    } catch { /* Storage optional. */ }
  }, [currentOrg, key, machinesError, pending, icons]);
  return { cloud: pending ? cached : icons, unavailableCloud: unavailable && cached ? cached : undefined };
}

export function UnavailableCloudTiles({ kind }: { kind: 'grid' | 'rail' }) {
  const { t } = useAdeI18n();
  const { unavailableCloud } = usePersonal();
  const { getIdentity, dark, refreshMachines } = useAdeRuntime();
  return <>{unavailableCloud?.map(({ id, name }) => {
    const identity = getIdentity(id);
    const label = (identity.name || name) + ' · ' + t('retry');
    return <button key={id} className="ade-computer-tile" type="button" role="tab"
      data-kind={kind} data-selected="false" aria-selected="false" title={label} aria-label={label}
      onClick={() => void refreshMachines()}>
      <span className="ade-computer-tile-mark">
        <ComputerMark shape={identity.shape} color={identity.color} size={18} dark={dark} />
      </span>
    </button>;
  })}</>;
}

interface Props {
  personalComputers: PersonalComputerRow[];
  cloud: Icon[] | null;
  preferred: string | null;
  choose: (key: string) => void;
}

export function StartupSidebar({ personalComputers: devices, cloud, preferred, choose }: Props) {
  const { hidden } = useComputerVisibility();
  const personalComputers = devices.filter(item => preferred === 'device:' + item.deviceId || !hidden.has(item.deviceId));
  const { t } = useAdeI18n();
  const { libraryState, personalComputersLoading, dark, getIdentity } = useAdeRuntime();
  const { leftSidebarLayout } = useWorkspacePreferences();
  const rail = libraryState.sidebarCollapsed || leftSidebarLayout === 'computer_rail';
  const show = cloud && (personalComputers.length || !personalComputersLoading) && (personalComputers.length || cloud.length);
  const tile = (key: string, name: string, mark: React.ReactNode) => (
    <button key={key} className="ade-computer-tile" type="button" role="tab"
      data-kind={rail ? 'rail' : 'grid'} data-selected={key === preferred}
      aria-selected={key === preferred} aria-label={name + ' · ' + t('device.loading')}
      onClick={() => choose(key)}>
      <span className="ade-computer-tile-mark">{mark}</span>
    </button>
  );
  return <aside className="ade-sidebar" data-layout={rail ? 'computer_rail' : 'computer_grid'}
    style={{ width: libraryState.sidebarCollapsed ? SIDEBAR_RAIL_WIDTH : libraryState.sidebarWidth, maxWidth: '40vw' }}>
    {!!show && <div className={rail ? 'ade-computer-rail' : 'ade-computer-grid'}>
      <div className={rail ? undefined : 'ade-computer-grid-tiles'} role="tablist" aria-label={t('sb.computers')}>
        {personalComputers.map(computer => tile('device:' + computer.deviceId, computer.name, <PersonalComputerMark computer={computer} />))}
        {cloud.map(icon => {
          const identity = getIdentity(icon.id);
          return tile('cloud:' + icon.id, identity.name || icon.name,
            <ComputerMark shape={identity.shape} color={identity.color} size={18} dark={dark} />);
        })}
      </div>
    </div>}
    {!libraryState.sidebarCollapsed && <AdeSidebarSkeleton />}
  </aside>;
}
