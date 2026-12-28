'use client';

import { useEffect, useState } from 'react';
import { ChevronDown, Monitor, Users } from 'lucide-react';
import { getProjectMembers, updateProject } from '@/client/application/projects/catalog';
import { useProjectMutations } from '@/lib/hooks/useDirectory';
import { useDeployment } from '@/contexts/Deployment';
import { ComputerMark } from '../computer/ComputerMark';
import { shapeLabel } from '../computer/computerShapes';
import { useAdeI18n } from '../i18n';
import { useAdeRuntime } from '../store/adeRuntime';
import { deleteBlocker, matchesComputer } from '../store/machineCatalog';
import type { CloudMachineCatalogItem, ComputerShape, WorkbenchSandboxInfo } from '../types';

type Computer = CloudMachineCatalogItem;

function CloudName({ machine }: { machine: Computer }) {
  const { t } = useAdeI18n();
  const { upsertProjectCache } = useProjectMutations();
  const { refreshCloudPermissions } = useAdeRuntime();
  const [value, setValue] = useState(machine.name);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const name = value.trim();
  const changed = name !== machine.name;
  const valid = name.length > 0 && !/\p{Control}/u.test(name);
  return <>
    <form className="ade-setting-line" onSubmit={async event => {
      event.preventDefault();
      if (saving || !valid || !changed) return;
      setSaving(true);
      setFailed(false);
      try {
        const updated = await updateProject(machine.id, { name });
        if (!matchesComputer(updated, machine.orgId) || updated.id !== machine.id) throw new Error('wrong_computer');
        await upsertProjectCache(machine.orgId, updated);
        setValue(updated.name);
      } catch {
        setFailed(true);
        void refreshCloudPermissions().catch(() => {});
      } finally {
        setSaving(false);
      }
    }}>
      <label htmlFor="ade-settings-name">{t('settings.name')}</label>
      <input id="ade-settings-name" className="ade-settings-input" value={value} disabled={saving}
        onChange={event => { setValue(event.target.value); setFailed(false); }}
        onKeyDown={event => {
          if (event.key === 'Escape' && !event.nativeEvent.isComposing && value !== machine.name) {
            event.preventDefault();
            event.stopPropagation();
            setValue(machine.name);
            setFailed(false);
          }
        }} />
      {changed && <button type="submit" className="ade-settings-action" disabled={!valid || saving}>{t('save')}</button>}
    </form>
    {failed && <p role="alert">{t('settings.computers.renameFailed')}</p>}
  </>;
}

function Audience({ machine }: { machine: Computer }) {
  const { t } = useAdeI18n();
  const { currentOrg } = useAdeRuntime();
  const [count, setCount] = useState<number | null>();
  const shared = machine.visibility === 'org';
  useEffect(() => {
    if (shared) return;
    let live = true;
    getProjectMembers(machine.id).then(list => {
      if (live) setCount(list.length);
    }).catch(() => { if (live) setCount(null); });
    return () => { live = false; };
  }, [machine.id, shared]);
  if (shared && currentOrg) return t('settings.computers.everyone', { workspace: currentOrg.name });
  if (count === undefined) return t('settings.busy');
  if (count === null) return t('settings.unknown');
  return count === 1 ? t('settings.onePerson') : t('settings.people', { count });
}

function CloudScreen({ machine }: { machine: Computer }) {
  const { t } = useAdeI18n();
  const { pool, getSpaceAccess, openSettings } = useAdeRuntime();
  const { billing } = useDeployment();
  const [sandbox, setSandbox] = useState<WorkbenchSandboxInfo | null>();
  const [revision, setRevision] = useState(0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState(false);
  useEffect(() => {
    let live = true;
    pool.readSandboxSettings(machine.id).then(value => {
      if (live) setSandbox(value);
    }).catch(() => { if (live) setSandbox(null); });
    return () => { live = false; };
  }, [machine.id, pool, revision]);
  const feature = sandbox?.features?.find(f => f.id === 'screen_stream');
  const locked = sandbox?.desktop_entitled === false || feature?.reason === 'desktop_plan_required';
  const enabled = sandbox?.settings?.screen_stream ?? feature?.enabled ?? true;
  const change = async (value: boolean) => {
    if (!sandbox || !machine.canManage || locked || saving || value === enabled) return;
    setSaving(true);
    setError(false);
    try {
      setSandbox(await pool.updateSandboxSettings(machine.id, { screen_stream: value }));
    } catch {
      setError(true);
    } finally {
      setSaving(false);
    }
  };
  function control() {
    if (sandbox === undefined) return <strong>{t('settings.busy')}</strong>;
    if (sandbox === null) return (
      <button type="button" className="ade-settings-action" onClick={() => {
        setSandbox(undefined);
        setRevision(r => r + 1);
      }}>{t('retry')}</button>
    );
    if (locked) {
      if (!billing || !getSpaceAccess(machine.id).isSpaceOwner) return <strong>{t('settings.unknown')}</strong>;
      return <button type="button" className="ade-settings-link" onClick={() => openSettings('plan')}>
        {t('settings.upgradePro')}
      </button>;
    }
    const text = t(enabled ? 'settings.computers.on' : 'settings.off');
    if (!machine.canManage) return <strong>{text}</strong>;
    return (
      <label className="ade-settings-dropdown">
        {text}
        <ChevronDown size={14} />
        <select disabled={saving} aria-label={t('settings.computers.screen')} value={enabled ? 'on' : 'off'}
          onChange={event => void change(event.target.value === 'on')}>
          <option value="off">{t('settings.off')}</option>
          <option value="on">{t('settings.computers.on')}</option>
        </select>
      </label>
    );
  }
  return <>
    <div className="ade-setting-line">
      <Monitor /><span>{t('settings.computers.screen')}</span>
      {control()}
    </div>
    {error && <p role="alert">{t('dr.settingsFailed')}</p>}
  </>;
}

export function CloudSettings({ machine }: { machine: Computer }) {
  const { t } = useAdeI18n();
  const runtime = useAdeRuntime();
  const { library, dark, currentOrg, closeSettings, requestComputerDeletion } = runtime;
  const { cloudScreen } = useDeployment();
  const fresh = currentOrg?.id === machine.orgId && !runtime.machinesError &&
    !runtime.discoveryFailed && !runtime.machinesLoading;
  const editable = fresh && machine.canManage;
  const identity = runtime.getIdentity(machine.id);
  const choices: ComputerShape[] = ['imacg4', 'imacg3', 'nextcube', 'mac1984', 'apple2', 'spectrum'];
  if (!choices.includes(identity.shape)) choices[0] = identity.shape;
  return (
    <section className="ade-settings-details ade-cloud-settings">
      {editable ? <CloudName key={machine.name} machine={machine} /> : (
        <div className="ade-setting-line"><span>{t('settings.name')}</span><strong>{machine.name}</strong></div>
      )}
      <div className="ade-setting-line">
        <span>{t('settings.looks')}</span>
        <div className="ade-settings-shapes">
          {(editable ? choices : [identity.shape]).map(shape => (
            <button key={shape} type="button" title={shapeLabel(shape)} aria-label={shapeLabel(shape)}
              disabled={!editable} aria-pressed={shape === identity.shape}
              onClick={() => { if (editable && shape !== identity.shape) library.setIdentity(machine.id, { ...identity, shape }); }}>
              <ComputerMark shape={shape} color={identity.color} size={20} dark={dark} />
            </button>
          ))}
        </div>
      </div>
      <div className="ade-setting-line ade-settings-break">
        <Users /><span>{t('settings.computers.who')}</span>
        <strong>{fresh && machine.canManageMembers ? <Audience machine={machine} /> : t('settings.unknown')}</strong>
      </div>
      {fresh && cloudScreen && <CloudScreen machine={machine} />}
      {fresh && !deleteBlocker(machine, runtime) && <div className="ade-setting-line ade-settings-break ade-settings-delete">
        <span>{t('settings.computers.deleteAll')}</span>
        <button type="button" className="ade-settings-action" onClick={() => {
          requestComputerDeletion(machine);
          closeSettings();
        }}>{t('settings.computers.delete')}</button>
      </div>}
    </section>
  );
}
