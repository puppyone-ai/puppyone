import { usePersonal, type PersonalWorkspaceState } from '../personal/navigation';
import type { ComputerMenuTarget } from '../sidebar/sidebarHelpers';
import { useAdeRuntime } from '../store/adeRuntime';
import { overviewEnabled } from '../store/overview';
import type { PersonalComputerRow } from '@/client/application/computers';
import type { CloudMachineCatalogItem } from '../types';
import { cloudScreenAccess } from './power';

interface ComputerActions {
  key: string;
  name: string;
  platform: PersonalComputerRow['platform'];
  offline: boolean;
  menu?: ComputerMenuTarget;
  newChat?: () => void;
  inspect?: () => void;
}

export type ComputerTarget = ComputerActions & (
  | { kind: 'personal'; workspace: PersonalWorkspaceState }
  | { kind: 'cloud'; machine: CloudMachineCatalogItem }
);

/** One projection of the current route. Never infer the target from a cached
 * cloud selection while a Server is connecting, paused or offline. */
export function useComputerTarget(): ComputerTarget | null {
  const { active } = usePersonal();
  const { activeMachine, openNewChat, library, homeState, poolState, getIdentity } = useAdeRuntime();
  if (active) {
    const { computer } = active;
    const online = computer.status === 'online';
    return {
      kind: 'personal', workspace: active, key: 'computer/' + computer.registrationId,
      name: computer.name, platform: computer.platform, offline: computer.status === 'offline',
      menu: computer.status === 'loading' ? undefined : { kind: 'computer', registrationId: computer.registrationId },
      newChat: online ? () => active.select({ id: '' }) : undefined,
      inspect: online ? () => active.reveal('files') : undefined,
    };
  }
  if (!activeMachine || (overviewEnabled && homeState.view === 'home')) return null;
  const { id, name, canRun } = activeMachine;
  const screen = cloudScreenAccess(canRun, poolState.sandbox[id]);
  return {
    kind: 'cloud', machine: activeMachine, key: 'cloud/' + id,
    name: getIdentity(id).name || name, platform: 'linux', offline: false,
    menu: { kind: 'machine', projectId: id },
    newChat: () => openNewChat(id, null),
    inspect: () => library.openDrawerSurface(screen.available ? 'screen' : 'files'),
  };
}
