import { useState } from 'react';
import { ChevronDown, RotateCw, ShieldCheck } from 'lucide-react';
import { PersonalSkeleton } from './PersonalSkeleton';
import { ProviderMark } from '../agentMarks';
import { type AdeMessageKey, useAdeI18n } from '../i18n';
import type { Provider, ProviderModel } from '@/client/application/personal/directory';
import type { PersonalWorkspaceState } from './navigation';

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
  // Only explicit choices travel with a turn. Showing the Server default must
  // never change the approval policy or persist a mode on another turn.
  return {
    models, current, setModel, efforts, chooseEffort, modes, chooseMode,
    options: { modelId: selected?.id ?? (effort ? current?.id : undefined), effort, modeId },
  };
}

const permissions: Record<string, AdeMessageKey> = {
  'approval:default': 'device.approval.default',
  'approval:untrusted': 'device.approval.untrusted',
  'approval:on-request': 'device.approval.request',
  'approval:never': 'device.approval.never',
  'approval:accept-edits': 'device.approval.edits',
  plan: 'device.approval.plan',
};

type Choices = ReturnType<typeof useChoices>;

function Permissions({ choices }: { choices: Choices }) {
  const { t } = useAdeI18n();
  const { modes, chooseMode, options } = choices;
  if (!modes.length) return <span className="ade-composer-policy" title={t('device.permissions')}>
    <ShieldCheck size={14} />{t('device.computerDefault')}
  </span>;
  const fallback = modes.find(id => id === 'approval:default' || id === 'default') ?? '';
  return <label title={t('device.permissions')}>
    <ShieldCheck size={14} />
    <select aria-label={t('device.mode')} value={options.modeId || fallback} onChange={event => chooseMode(event.target.value)}>
      {!fallback && <option value="">{t('device.computerDefault')}</option>}
      {modes.map(id => <option key={id} value={id}>{Object.hasOwn(permissions, id) ? t(permissions[id]) : id}</option>)}
    </select><ChevronDown size={12} />
  </label>;
}

function ModelPicker({ choices, provider }: { choices: Choices; provider: Provider }) {
  const { t } = useAdeI18n();
  const { current, models, setModel, efforts, options, chooseEffort } = choices;
  return <div className="ade-composer-model" title={provider.displayName || provider.id}>
    <ProviderMark id={provider.iconKey || provider.id} placement="picker" />
    {current ? <label>
      <select aria-label={t('device.model')} value={current.id} onChange={event => setModel(event.target.value)}>
        {models.map(item => <option key={item.id} value={item.id}>{item.displayName || item.id}</option>)}
      </select>{!efforts.length && <ChevronDown size={12} />}
    </label> : <span>{provider.displayName || provider.id}</span>}
    {efforts.length > 0 && <label className="ade-composer-effort">
      <select aria-label={t('device.effort')} value={options.effort || current?.defaultReasoningEffort || efforts[0]}
        onChange={event => chooseEffort(event.target.value)}>
        {efforts.map(id => <option key={id} value={id}>{id}</option>)}
      </select><ChevronDown size={12} />
    </label>}
  </div>;
}

function PendingPicker({ workspace, id }: { workspace: PersonalWorkspaceState; id?: string }) {
  const { t } = useAdeI18n();
  if (workspace.loadingProviders) return <PersonalSkeleton kind="controls" />;
  const label = (id ? id + ' · ' : '') + t(workspace.providerError ?? 'device.modelsFailed');
  return <div className="ade-composer-model" title={label}>
    {id && <ProviderMark id={id} placement="picker" />}
    <span role="status">{label}</span>
    <button type="button" className="ade-row-icon-btn" aria-label={t('device.refreshModels')}
      title={t('device.refreshModels')} onClick={workspace.refreshProviders}><RotateCw size={14} /></button>
  </div>;
}

export function usePersonalPicker(workspace: PersonalWorkspaceState, fixed?: string) {
  const { t } = useAdeI18n();
  const { providers } = workspace;
  const [agent, chooseAgent] = useState('');
  const provider = fixed ? providers.find(item => item.id === fixed)
    : providers.find(item => item.id === agent) ?? providers.find(p => modelList(p).length) ?? providers[0];
  const choices = useChoices(provider);
  const resetMode = () => choices.chooseMode('');
  const picker = <>
    {provider && !fixed && <label>
      <select aria-label={t('device.agent')} value={provider.id} onChange={event => {
        chooseAgent(event.target.value);
        choices.setModel('');
        resetMode();
      }}>
        {providers.map(item => <option key={item.id} value={item.id}>{item.displayName || item.id}</option>)}
      </select><ChevronDown size={12} />
    </label>}
    {provider ? <>
      <Permissions choices={choices} />
      <ModelPicker provider={provider} choices={choices} />
    </> : <PendingPicker workspace={workspace} id={fixed} />}
  </>;
  return { picker, providerId: provider?.id, options: choices.options, resetMode, ready: !!provider };
}
