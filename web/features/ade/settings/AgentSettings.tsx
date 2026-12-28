'use client';

import { useEffect, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { cliEntry, discoverAgents } from '@/client/application/cloudComputers/cli';
import { ProviderMark } from '../agentMarks';
import { useAdeI18n } from '../i18n';
import { usePersonal, type PersonalWorkspaceState } from '../personal/navigation';
import { useAdeRuntime } from '../store/adeRuntime';

type Agent = { id: string; label: string; models: string[] };

function personalAgents(active: PersonalWorkspaceState): Agent[] {
  return active.providers.map(item => ({
    id: item.iconKey || item.id, label: item.displayName,
    models: item.modelInfos?.length ? item.modelInfos.map(m => m.displayName || m.id) : item.models ?? [],
  }));
}

export function AgentSettings({ models }: { models: boolean }) {
  const { t } = useAdeI18n();
  const { active } = usePersonal();
  const { activeMachine, openSettings } = useAdeRuntime();
  const [result, setResult] = useState<{ id: string; agents: Agent[] }>();
  const [version, setVersion] = useState(0);
  const project = !active && activeMachine?.canRun ? activeMachine.id : null;
  useEffect(() => {
    if (!project) return;
    let live = true;
    discoverAgents(project, false, version > 0).then(({ found, hostedModels }) => {
      if (!live) return;
      const agents: Agent[] = found.map(entry => ({
        id: entry.id, label: cliEntry(entry.id).label, models: entry.models.map(m => m.label || m.id),
      }));
      if (hostedModels.length) agents.unshift({
        id: 'puppyone-agent', label: t('picker.puppyoneAgent'), models: hostedModels.map(m => m.label || m.id),
      });
      setResult({ id: project, agents });
    }).catch(() => { if (live) setResult({ id: project, agents: [] }); });
    return () => { live = false; };
  }, [project, t, version]);
  let agents = result?.id === project ? result.agents : undefined;
  if (active) agents = personalAgents(active);
  const waiting = active ? active.loadingProviders : project && !agents;
  return (
    <div className="ade-settings-details">
      {active || project ? <>
        <div className="ade-setting-line">
          <span>{active?.computer.name ?? activeMachine?.name}</span>
          <button type="button" className="ade-settings-action" disabled={!!waiting}
            onClick={() => {
              if (active) active.refreshProviders();
              else { setResult(undefined); setVersion(n => n + 1); }
            }}><RefreshCw size={14} />{t('settings.refresh')}</button>
        </div>
        <p>{t(models ? 'settings.modelsHelp' : 'settings.agentsHelp')}</p>
        <AgentRows waiting={!!waiting} agents={agents} models={models} />
      </> : <p>{t('settings.noAgent')}</p>}
      <button type="button" className="ade-settings-link"
        onClick={() => openSettings('computers')}>{t('settings.nav.computers')}</button>
    </div>
  );
}

function AgentRows({ waiting, agents, models }: { waiting: boolean; agents?: Agent[]; models: boolean }) {
  const { t } = useAdeI18n();
  const { active } = usePersonal();
  if (waiting) return <p role="status">{t('settings.busy')}</p>;
  if (!agents?.length) return <p role="status">{t(active?.providerError || 'settings.unknown')}</p>;
  return <>{agents.map(agent => (
    <div className="ade-setting-line" key={agent.id}>
      <ProviderMark id={agent.id} placement="picker" />
      <span>{agent.label}</span>
      {models && <strong>{agent.models.join(', ') || t('picker.auto')}</strong>}
    </div>
  ))}</>;
}
