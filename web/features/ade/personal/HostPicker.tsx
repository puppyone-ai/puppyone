import { useState } from 'react';
import { ChevronDown, RotateCw, ShieldCheck } from 'lucide-react';
import { HostAgentMark } from '../agentMarks';
import { useAdeI18n } from '../i18n';
import type { Provider, ProviderModel } from './directory';
import type { HostWorkspace } from './navigation';

function modelList(provider?: Provider): ProviderModel[] {
  if (provider?.modelInfos?.length) return provider.modelInfos;
  return provider?.models?.map(id => ({ id })) ?? [];
}

function useChoices(provider?: Provider) {
  const [model, chooseModel] = useState('');
  const [reasoning, chooseEffort] = useState('');
  const [mode, chooseMode] = useState('');
  const models = modelList(provider);
  const selected = models.find(item => item.id === model);
  const current = selected ?? models.find(item => item.isDefault) ?? models[0];
  const efforts = current?.reasoningEfforts ?? [];
  const effort = efforts.includes(reasoning) ? reasoning : undefined;
  const modes = provider?.modes ?? [];
  const modeId = modes.includes(mode) ? mode : undefined;
  const setModel = (id: string) => { chooseModel(id); chooseEffort(''); };
  // Only explicit choices travel with a turn. Showing the Host default must
  // never change the approval policy or persist a mode on another turn.
  return {
    models, current, setModel, efforts, chooseEffort, modes, chooseMode,
    options: { modelId: selected?.id ?? (effort ? current?.id : undefined), effort, modeId },
  };
}

export function useHostPicker(workspace: HostWorkspace, fixed?: string) {
  const { t } = useAdeI18n();
  const { providers, refreshProviders, loadingProviders } = workspace;
  const [agent, chooseAgent] = useState('');
  const providerId = fixed || agent || providers[0]?.id;
  const provider = providers.find(item => item.id === providerId);
  const { models, current, setModel, efforts, chooseEffort, modes, chooseMode, options } = useChoices(provider);
  const resetMode = () => chooseMode('');
  const picker = <div className="po-host-picker">
    {provider && !fixed && <label>
      <select aria-label={t('device.agent')} value={provider.id} onChange={event => {
        chooseAgent(event.target.value);
        setModel('');
        resetMode();
      }}>
        {providers.map(item => <option key={item.id} value={item.id}>{item.displayName || item.id}</option>)}
      </select><ChevronDown size={13} />
    </label>}
    {modes.length > 0 && <label>
      <ShieldCheck size={15} />
      <select aria-label={t('device.mode')} value={options.modeId || modes[0]} onChange={event => chooseMode(event.target.value)}>
        {modes.map(id => <option key={id} value={id}>{id.replace(/^approval:/, '')}</option>)}
      </select><ChevronDown size={13} />
    </label>}
    <div className="po-host-model">
      {providerId && <HostAgentMark id={provider?.iconKey || providerId} color />}
      {!provider && (loadingProviders ? <span role="status">{t('device.loading')}</span> :
        <button type="button" className="ade-row-icon-btn" aria-label={t('device.refreshModels')}
          title={t('device.refreshModels')} onClick={refreshProviders}><RotateCw size={14} /></button>)}
      {provider && (current ? <label>
        <select aria-label={t('device.model')} value={current.id} onChange={event => setModel(event.target.value)}>
          {models.map(item => <option key={item.id} value={item.id}>{item.displayName || item.id}</option>)}
        </select><ChevronDown size={13} />
      </label> : <span>{provider.displayName || provider.id}</span>)}
      {efforts.length > 0 && <label>
        <select aria-label={t('device.effort')} value={options.effort || current?.defaultReasoningEffort || efforts[0]}
          onChange={event => chooseEffort(event.target.value)}>
          {efforts.map(id => <option key={id} value={id}>{id}</option>)}
        </select><ChevronDown size={13} />
      </label>}
    </div>
  </div>;
  return { picker, providerId, options, resetMode };
}
