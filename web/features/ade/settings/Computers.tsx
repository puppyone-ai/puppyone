'use client';

import { useState } from 'react';
import { ChevronDown, Cloud, FolderClosed, Laptop, Monitor, Plus, RefreshCw, Terminal } from 'lucide-react';
import type { PersonalComputerRow } from '@/client/application/computers';
import { useComputerDirectory, useDeployment } from '@/contexts/Deployment';
import { useAdeI18n } from '../i18n';
import { usePersonal } from '../personal/navigation';
import { useAdeRuntime, type AdeRuntimeContextValue } from '../store/adeRuntime';
import { useComputerVisibility } from '../store/sidebarComputers';
import type { MachineRow } from '../store/machineCatalog';
import { PersonalComputerMark } from '../computer/PersonalComputer';
import { ComputerMark } from '../computer/ComputerMark';
import { CloudSettings } from './CloudSettings';

type Listed = Exclude<MachineRow, { kind: 'creation' }>;

function ComputerTile({ item, selected, choose }: { item: Listed; selected: boolean; choose: () => void }) {
  const { dark, getIdentity, poolState } = useAdeRuntime();
  const { t } = useAdeI18n();
  const personal = item.kind === 'personal';
  const name = personal ? item.computer.name : item.machine.name;
  const identity = !personal && getIdentity(item.machine.id);
  const cloudStatus = { live: 'online', connecting: 'connecting', failed: 'offline', cold: 'asleep' } as const;
  const status = personal ? item.computer.status : cloudStatus[poolState.compute[item.machine.id]?.status ?? 'cold'];
  return (
    <button type="button" className="ade-shelf-tile" aria-pressed={selected} onClick={choose}
      title={!personal && item.machine.spaceLabel ? name + ' · ' + item.machine.spaceLabel : name}>
      <span className="ade-computer-icon" aria-hidden="true">
        {personal && <PersonalComputerMark computer={item.computer} size={36} />}
        {identity && <ComputerMark shape={identity.shape} color={identity.color} dark={dark} size={36} />}
      </span>
      <span className="ade-settings-clip">{name}</span>
      <small data-online={status === 'online'}>{t(status === 'asleep' ? 'settings.asleep' : `device.${status}`)}</small>
    </button>
  );
}

function folderLabel(folder: PersonalComputerRow['folders'][number]) {
  if (!folder.writable) return 'settings.view';
  return folder.agent ? 'settings.computers.editAgents' : 'settings.edit';
}

function commands(computer: PersonalComputerRow) {
  if (computer.commandsEnabled === undefined) return 'settings.noGrant';
  return computer.commandsEnabled ? 'settings.allowed' : 'settings.off';
}

function Visibility({ computer }: { computer: PersonalComputerRow }) {
  const { t } = useAdeI18n();
  const { hidden, setShown } = useComputerVisibility();
  const [error, setError] = useState(false);
  const shown = !hidden.has(computer.deviceId);
  return <>
    <div className="ade-setting-line ade-settings-break">
      <span>{t('settings.showInSidebar')}</span>
      <button type="button" role="switch" aria-checked={shown} aria-label={t('settings.showInSidebar')}
        className="ade-settings-toggle" title={t('settings.hideHint')}
        onClick={() => setError(!setShown(computer.deviceId, !shown))} />
    </div>
    {error && <p role="alert">{t('settings.hideError')}</p>}
  </>;
}

function SharedPermissions({ computer }: { computer: PersonalComputerRow }) {
  const { t } = useAdeI18n();
  const [expanded, setExpanded] = useState(false);
  const { screenRelay } = useDeployment();
  const { folders, name, status, catalogStale } = computer;
  const available = !catalogStale && status === 'online';
  // Directory flags can deny a screen. Only a live probe could grant it.
  const screen = computer.screenDisabled ? t('settings.off') : t('settings.checkOnHost', { host: name });
  return (
    <section className="ade-settings-details">
      <h3>{t('settings.useFromWeb', { host: name })}</h3>
      <p>{t('settings.computers.changeOn', { host: name })}</p>
      {!available ? <p role="status">{t(catalogStale ? 'sb.permissionsUnavailable' : `device.${status}`)}</p> : <>
        <div className="ade-setting-line">
          <FolderClosed /><span>{t('settings.computers.files')}</span>
          {folders.length ? <button type="button" aria-expanded={expanded} className="ade-settings-dropdown"
            onClick={() => setExpanded(!expanded)}>
            <span className="ade-settings-clip">{folders.map(f => f.home ? t('settings.home') : f.name).join(', ')}</span>
            <ChevronDown size={14} />
          </button> : <strong>{t('settings.off')}</strong>}
        </div>
        {expanded && folders.map(folder => (
          <div className="ade-setting-line ade-grant-line" key={folder.id}>
            <span className="ade-settings-clip" title={folder.name}>{folder.home ? t('settings.home') : folder.name}</span>
            <strong>{t(folderLabel(folder))}</strong>
          </div>
        ))}
        {screenRelay && <div className="ade-setting-line">
          <Monitor /><span>{t('settings.computers.screen')}</span><strong>{screen}</strong>
        </div>}
        <div className="ade-setting-line">
          <Terminal /><span>{t('settings.computers.commands')}</span>
          <strong>{t(commands(computer))}</strong>
        </div>
      </>}
      {status !== 'loading' && <Visibility computer={computer} />}
    </section>
  );
}

function canAddCloud(runtime: AdeRuntimeContextValue, cloud: boolean) {
  const { currentOrg, machinesError, machinesLoading } = runtime;
  return !!(cloud && currentOrg && currentOrg.role !== 'viewer' && currentOrg.can_create_projects !== false
    && !runtime.creatingMachine && !machinesError && !machinesLoading && !runtime.discoveryFailed);
}

function AddComputer({ canCreate, newCloud }: { canCreate: boolean; newCloud: () => void }) {
  const { t } = useAdeI18n();
  const { userId, refreshMachines } = useAdeRuntime();
  const directory = useComputerDirectory(userId);
  return (
    <section className="ade-settings-details">
      {directory.personal && <>
        <h3><Laptop size={17} />{t('settings.connect')}</h3>
        <p>{t('settings.addHelp')}</p>
        <button type="button" className="ade-settings-action" onClick={() => void refreshMachines().catch(() => {})}>
          <RefreshCw size={14} />{t('settings.refresh')}
        </button>
      </>}
      {canCreate && <div className="ade-setting-line">
        <Cloud /><span>{t('settings.addCloud')}</span>
        <button type="button" className="ade-settings-action" onClick={newCloud}>{t('dr.create')}</button>
      </div>}
    </section>
  );
}

function Selected({ item, waiting, failed }: { item?: Listed; waiting: boolean; failed: boolean }) {
  const { t } = useAdeI18n();
  if (item?.kind === 'personal') return <SharedPermissions key={item.key} computer={item.computer} />;
  if (item) return <CloudSettings key={item.key} machine={item.machine} />;
  return failed ? null : <p role="status">{t(waiting ? 'settings.busy' : 'settings.unknown')}</p>;
}

export function Computers() {
  const { t } = useAdeI18n();
  const { active } = usePersonal();
  const runtime = useAdeRuntime();
  const { machineRows, activeMachine, userId, currentOrg, machinesLoading, discoveryFailed,
    machinesError, personalComputersFailed, personalComputersLoading, refreshMachines } = runtime;
  const directory = useComputerDirectory(userId);
  const [choice, setChoice] = useState<string>();
  const items = machineRows.filter((row): row is Listed =>
    row.kind === 'personal' || (row.kind === 'machine' && row.machine.orgId === currentOrg?.id));
  const selected = items.find(row => row.key === choice) ??
    items.find(row => row.kind === 'personal' ? row.computer.registrationId === active?.computer.registrationId
      : !active && row.machine.id === activeMachine?.id) ?? items[0];
  const waiting = machinesLoading || personalComputersLoading;
  const failed = personalComputersFailed || machinesError || discoveryFailed;
  const canCreate = canAddCloud(runtime, !!directory.cloud);
  const add = !!directory.personal || !!canCreate;
  const adding = add && (choice === 'add' || (!selected && !waiting));
  const newCloud = () => {
    if (!canCreate) return;
    runtime.closeSettings();
    runtime.setNewMachineOpen(true);
  };
  return <>
    {(items.length > 0 || add) && <div className="ade-computer-shelf" role="group" aria-label={t('settings.nav.computers')}>
      {items.map(row => <ComputerTile key={row.key} item={row}
        selected={!adding && selected === row} choose={() => setChoice(row.key)} />)}
      {add && <button type="button" className="ade-shelf-tile ade-computer-add" aria-pressed={adding}
        onClick={() => directory.personal ? setChoice('add') : newCloud()}>
        <span className="ade-computer-icon"><Plus size={20} strokeWidth={1.7} /></span>
        <span>{t('settings.computers.add')}</span>
      </button>}
    </div>}
    {failed && <div className="ade-setting-line" role="alert"><span>{t('sb.permissionsUnavailable')}</span>
      <button type="button" className="ade-settings-action" onClick={() => void refreshMachines().catch(() => {})}>
        <RefreshCw size={14} />{t('retry')}
      </button>
    </div>}
    {adding ? <AddComputer canCreate={canCreate} newCloud={newCloud} />
      : <Selected item={selected} waiting={waiting} failed={!!failed} />}
  </>;
}
