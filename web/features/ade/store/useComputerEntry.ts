import { useEffect, useLayoutEffect, useMemo, useState } from 'react';
import { useAdeRuntime } from './adeRuntime';
import { resolveTargetMachineId } from './machineSelection';
import { overviewEnabled } from './overview';
import type { PersonalComputerRow } from '@/client/application/computers';

type Choice = { owner: string | null; key: string | null; pending?: boolean };
const storageKey = (owner: string) => 'puppyone.ade.computer.' + owner;

function readChoice(owner: string | null) {
  if (!owner) return null;
  try {
    const saved = localStorage.getItem(storageKey(owner));
    if (saved) return saved;
    const legacy = localStorage.getItem('puppyone.ade.host.' + owner);
    return legacy ? 'device:' + legacy : null;
  } catch { return null; }
}

// Keep the current tab pinned even when polling changes row order, another
// computer comes online, or another tab changes the next launch preference.
function useChoice(owner: string | null) {
  const [choice, setChoice] = useState<Choice>();
  const saved = useMemo(() => readChoice(owner), [owner]);
  const current = choice?.owner === owner ? choice : undefined;
  const preferred = current ? current.key : saved;
  return { preferred, setChoice, restoring: !current || current.pending, explicitHome: current?.key === null };
}

function useRememberComputer(owner: string | null, key: string | undefined, select: (next: Choice) => void) {
  useEffect(() => {
    if (!owner || !key) return;
    select({ owner, key });
    try { localStorage.setItem(storageKey(owner), key); } catch { /* Optional. */ }
  }, [owner, key, select]);
}

type Runtime = ReturnType<typeof useAdeRuntime>;

function waitingForCatalog(runtime: Runtime) {
  return runtime.machinesLoading && !overviewEnabled && !runtime.newMachineOpen && !runtime.creatingMachine;
}

function resolveEntry(runtime: Runtime, personalComputers: PersonalComputerRow[], choice: ReturnType<typeof useChoice>) {
  const { machines, catalogSettled, personalComputersFailed, libraryState, machinesError } = runtime;
  // No catalog verdict yet. Keep the saved target, but let the user see and retry the error.
  if (runtime.discoveryFailed) return {};
  const { preferred, restoring } = choice;
  const device = personalComputers.find(item => 'device:' + item.deviceId === preferred);
  // Prepare a remembered device in parallel with the initial project query.
  // Only the first paint waits for both catalogs, never a background refresh.
  if (restoring && waitingForCatalog(runtime)) return { device, waiting: true };
  if (device) return { device };
  if (overviewEnabled) return { device: personalComputers.find(item => item.status === 'online') ?? personalComputers[0] };
  const cloud = machines.find(item => 'cloud:' + item.id === preferred);
  if (cloud) return { project: cloud.id };
  // An empty workspace must still allow creation while discovery runs.
  if (!catalogSettled) return { waiting: Boolean(preferred || machines.length || personalComputers.length) };
  // On cold failure a missing preferred machine isn't a confirmed removal.
  if (preferred?.startsWith('device:') && personalComputersFailed) return {};
  if (preferred?.startsWith('cloud:') && machinesError) return {};
  const fallback = personalComputers.find(item => item.status === 'online') ?? personalComputers[0];
  if (fallback) return { device: fallback };
  const project = resolveTargetMachineId(machines, {
    currentActiveId: libraryState.active.projectId,
    restoredProjectId: libraryState.restoredProjectId,
    catalogSettled,
  });
  return { project };
}

export function useComputerEntry(personalComputers: PersonalComputerRow[]) {
  const runtime = useAdeRuntime();
  const { userId, home, homeState, goHome, library, activeMachine } = runtime;
  const choice = useChoice(userId);
  const { setChoice, explicitHome } = choice;
  const open = (computer: PersonalComputerRow) => {
    if (!goHome()) return;
    home.backToGrid();
    home.closeChat();
    setChoice({ owner: userId, key: 'device:' + computer.deviceId });
  };
  const clear = () => setChoice({ owner: userId, key: null });
  const atEntry = homeState.view === 'home' && !homeState.chat && !homeState.detail && !homeState.focusedProjectId;
  const entry = userId && atEntry && !explicitHome ? resolveEntry(runtime, personalComputers, choice) : {};
  const cloud = homeState.view === 'computer' ? activeMachine?.id : undefined;
  const selected = !entry.waiting && entry.device && entry.device.status !== 'loading' ? 'device:' + entry.device.deviceId : undefined;
  useRememberComputer(userId, cloud ? 'cloud:' + cloud : selected, setChoice);

  // Restore the regular single-computer workspace without a second history
  // entry, opening a drawer or starting a screen preview.
  useLayoutEffect(() => {
    if (!entry.project || home.getSnapshot().view !== 'home') return;
    home.enterComputer();
    library.ensureActiveProject(entry.project);
  }, [entry.project, home, library]);
  const choose = (key: string) => setChoice({ owner: userId, key, pending: true });
  return { open, clear, target: entry.device, waiting: entry.waiting, preferred: choice.preferred, choose };
}
