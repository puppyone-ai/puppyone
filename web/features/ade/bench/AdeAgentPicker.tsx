'use client';

/**
 * The composer's Agent picker and the cloud-CLI status strip above it — the
 * web twin of the desktop's session menu + `agent_compute/setup_flow.rs`.
 *
 * The picker lists PuppyOne's hosted Agents and the member's own CLIs
 * (Codex, Claude Code, GitHub Copilot). A CLI that isn't ready yet shows the
 * one step the person takes — signing in — in the strip; installing and
 * waking the cloud computer happen on their own.
 */
import React from 'react';
import { Check, ChevronDown, RefreshCw, X } from 'lucide-react';
import { AdeSpinner } from '../loading/AdeLoadingMark';
import { useAdeI18n } from '../i18n';
import { walkAdeMenu } from '../menu/AdeMenu';
import { CLI_CATALOG, cliEntry, type CliProviderId, type CloudCliModel, type DiscoveredCli } from '@/client/application/cloudComputers/cli';
import { useByoStore, useByoProject } from '../byo/byoStore';
import { byoErrorText } from '../byo/errors';
import { cliReadiness, type ByoProjectState, type CliReadiness } from '../byo/readiness';
import { useDeployment } from '@/contexts/Deployment';
import { HOSTED_MODELS, HOSTED_REASONING_EFFORTS, type ProjectAgentConfig } from '@/client/application/agent/managed';
import { AgentLauncherIcon } from '../agentMarks';

type Translate = ReturnType<typeof useAdeI18n>['t'];

/** The model a CLI runs when the person picked none ("Auto"). */
export function defaultCliModel(cli: DiscoveredCli | undefined): CloudCliModel | null {
  if (!cli || cli.models.length === 0) return null;
  return cli.models.find(m => m.isDefault) ?? cli.models[0];
}

function pillText(readiness: CliReadiness, t: Translate): string {
  switch (readiness.kind) {
    case 'ready':
      return t('picker.ready');
    case 'needs_setup':
      return t('picker.setup');
    case 'needs_sign_in':
      return t('picker.signIn');
    case 'failed':
      return t('retry');
    case 'not_offered':
      return t('picker.notOffered');
    case 'no_models':
      return t('picker.refresh');
    default:
      return t('picker.preparing');
  }
}

function cliSubtitle(cli: CliProviderId, project: ByoProjectState, t: Translate): string {
  const found = project.clis[cli];
  const account = found?.account;
  if (account?.plan) return t('picker.usesPlan', { plan: account.plan });
  if (account?.email || account?.label) return account.email || account.label;
  return cliEntry(cli).account;
}

function MenuCliRows({
  project,
  dark,
  activeCli,
  onSelect,
  onRefresh,
}: {
  project: ByoProjectState;
  dark: boolean;
  activeCli: CliProviderId | null;
  onSelect: (cli: CliProviderId) => void;
  onRefresh: () => void;
}) {
  const { t } = useAdeI18n();
  return (
    <>
      <div className="ade-session-popover-caption-row">
        <span className="ade-session-popover-caption">{t('picker.yourAgents')}</span>
        <button
          type="button"
          className="ade-row-icon-btn"
          title={t('picker.refresh')}
          aria-label={t('picker.refresh')}
          onClick={onRefresh}
        >
          <RefreshCw size={11} className={project.loading ? 'ade-spin' : undefined} />
        </button>
      </div>
      {CLI_CATALOG.filter(entry => !project.discovered || project.catalog.includes(entry.id)).map(entry => {
        const readiness = cliReadiness(project, entry.id);
        const active = activeCli === entry.id;
        return (
          <button
            key={entry.id}
            type="button"
            role="menuitem"
            className="ade-session-model-row"
            data-active={active ? 'true' : 'false'}
            data-cli={entry.id}
            disabled={readiness.kind === 'not_offered'}
            onClick={() => onSelect(entry.id)}
          >
            <span className="ade-session-model-mark">
              <AgentLauncherIcon brand={entry.id} dark={dark} compact={false} lit={active} />
            </span>
            <div className="ade-session-model-info">
              <span className="ade-session-model-name">{entry.label}</span>
              <span className="ade-session-model-sub">{cliSubtitle(entry.id, project, t)}</span>
            </div>
            {active ? (
              <Check size={14} strokeWidth={2} />
            ) : (
              <span className="ade-byo-status-pill" data-ready={readiness.kind === 'ready' ? 'true' : 'false'}>
                {pillText(readiness, t)}
              </span>
            )}
          </button>
        );
      })}
    </>
  );
}

function MenuHostedRows({
  hostedAgents,
  dark,
  active,
  activeHostedId,
  onSelect,
}: {
  hostedAgents: readonly ProjectAgentConfig[];
  dark: boolean;
  active: boolean;
  activeHostedId: string | null;
  onSelect: (agentId: string | null) => void;
}) {
  const { t } = useAdeI18n();
  const rows: Array<{ id: string | null; name: string; sub: string }> =
    hostedAgents.length > 0
      ? hostedAgents.map(agent => ({ id: agent.id, name: agent.name, sub: agent.model || t('picker.puppyoneAgentSub') }))
      : [{ id: null, name: t('picker.puppyoneAgent'), sub: t('picker.puppyoneAgentSub') }];
  return (
    <>
      {rows.map(row => {
        const isActive = active && (row.id === null || row.id === activeHostedId);
        return (
          <button
            key={row.id ?? 'default'}
            type="button"
            role="menuitem"
            className="ade-session-model-row"
            data-active={isActive ? 'true' : 'false'}
            onClick={() => onSelect(row.id)}
          >
            <span className="ade-session-model-mark">
              <AgentLauncherIcon brand="hosted" dark={dark} compact={false} lit={isActive} />
            </span>
            <div className="ade-session-model-info">
              <span className="ade-session-model-name">{row.name}</span>
              <span className="ade-session-model-sub">{row.sub}</span>
            </div>
            {isActive && <Check size={14} strokeWidth={2} />}
          </button>
        );
      })}
    </>
  );
}

interface ModelChoice {
  id: string | null;
  label: string;
}

function MenuModelAndEffort({
  launcher = false,
  models,
  selectedModel,
  efforts,
  effort,
  onSelectModel,
  onSelectEffort,
}: {
  launcher?: boolean;
  models: readonly ModelChoice[];
  selectedModel: string | null;
  efforts: readonly string[];
  effort: string | null;
  onSelectModel: (model: string | null) => void;
  onSelectEffort: (effort: string) => void;
}) {
  const { t } = useAdeI18n();
  return (
    <>
      {!launcher && <div className="ade-session-popover-caption">{t('picker.model')}</div>}
      <div className="ade-session-model-chips">
        {models.map(model => (
          <button
            key={model.id ?? 'auto'}
            type="button"
            className="ade-session-chip-btn"
            role={launcher ? 'menuitemradio' : undefined}
            aria-checked={launcher ? model.id === selectedModel : undefined}
            data-active={(model.id ?? null) === selectedModel ? 'true' : 'false'}
            onClick={() => onSelectModel(model.id)}
          >
            <span>{launcher ? cleanModelLabel(model.label) : model.label}</span>
            {launcher && model.id === selectedModel && <Check size={14} aria-hidden />}
          </button>
        ))}
      </div>
      {efforts.length > 0 && (
        <>
          <div className="ade-menu-divider" />
          {!launcher && <div className="ade-session-popover-caption">{t('picker.reasoning')}</div>}
          <div
            className="ade-reasoning-bar"
            role="group"
            aria-label={t('picker.reasoning')}
            style={{ gridTemplateColumns: `repeat(${efforts.length}, 1fr)` }}
          >
            {efforts.map(value => (
              <button
                key={value}
                type="button"
                className="ade-reasoning-seg"
                aria-pressed={effort === value}
                data-active={effort === value ? 'true' : 'false'}
                onClick={() => onSelectEffort(value)}
              >
                {t(`effort.${value}` as Parameters<Translate>[0])}
              </button>
            ))}
          </div>
        </>
      )}
    </>
  );
}

/** Models and reasoning levels the picker offers for the current Agent. */
export function pickerChoices(opts: {
  providerKind: 'hosted' | 'byo';
  cli: DiscoveredCli | undefined;
  selectedModel: string | null;
  reasoningEffort: string | null;
  autoLabel: string;
  hostedModels?: DiscoveredCli['models'];
}): { models: ModelChoice[]; efforts: readonly string[]; effort: string | null; modelHint: string | null } {
  if (opts.providerKind === 'hosted' && opts.hostedModels === undefined) {
    return {
      models: [{ id: null, label: opts.autoLabel }, ...HOSTED_MODELS.map(id => ({ id, label: id }))],
      efforts: HOSTED_REASONING_EFFORTS,
      effort: opts.reasoningEffort ?? 'medium',
      modelHint: opts.selectedModel,
    };
  }
  const models = opts.providerKind === 'hosted' ? opts.hostedModels ?? [] : opts.cli?.models ?? [];
  const current = models.find(m => m.id === opts.selectedModel) ?? (opts.providerKind === 'hosted'
    ? models.find(m => m.isDefault) ?? models[0] : defaultCliModel(opts.cli));
  const efforts = current?.reasoning ?? [];
  const effort =
    opts.reasoningEffort && (efforts as readonly string[]).includes(opts.reasoningEffort)
      ? opts.reasoningEffort
      : current?.defaultReasoning ?? null;
  return {
    models: [{ id: null, label: opts.autoLabel }, ...models.map(m => ({ id: m.id, label: m.label || m.id }))],
    efforts,
    effort,
    modelHint: current?.label ?? opts.selectedModel,
  };
}

/** What the trigger and menu show for the current pick. */
function sessionMenuView(opts: {
  project: ByoProjectState;
  launcher: boolean;
  hostedAgents: readonly ProjectAgentConfig[];
  byo: CliProviderId | null;
  selectedAgentId: string | null;
  selectedModel: string | null;
  reasoningEffort: string | null;
  t: Translate;
}) {
  const { project, hostedAgents, byo, t } = opts;
  const activeHosted = hostedAgents.find(a => a.id === opts.selectedAgentId) ?? hostedAgents[0] ?? null;
  const choices = pickerChoices({
    providerKind: byo ? 'byo' : 'hosted',
    cli: byo ? project.clis[byo] : undefined,
    // A sleeping computer has not offered any models yet. The launcher
    // can still send with Auto, but must not present speculative model IDs.
    hostedModels: opts.launcher ? project.hostedModels ?? [] : project.hostedModels,
    selectedModel: opts.selectedModel,
    reasoningEffort: opts.reasoningEffort,
    autoLabel: t('picker.auto'),
  });
  if (!byo) {
    return {
      byo,
      activeHosted,
      choices,
      triggerLabel: activeHosted?.name || t('picker.puppyoneAgent'),
      modelHint: choices.modelHint || activeHosted?.model || null,
      showModels: true,
    };
  }
  const ready = cliReadiness(project, byo).kind === 'ready';
  return {
    byo,
    activeHosted,
    choices,
    triggerLabel: cliEntry(byo).label,
    modelHint: ready ? choices.modelHint : null,
    showModels: ready,
  };
}

type MenuView = ReturnType<typeof sessionMenuView>;

function cleanModelLabel(value: string) {
  return value.replace(/ \((recommended|default)\)$/i, '').trim();
}

function pickerSummary(view: MenuView, launcher: boolean, t: Translate) {
  const { triggerLabel, modelHint, choices } = view;
  if (!launcher) return { label: triggerLabel, detail: modelHint };
  const model = cleanModelLabel(modelHint ?? '');
  const label = model && model.toLowerCase() !== 'default' ? model : triggerLabel;
  const effort = view.showModels && model && choices.effort;
  const detail = effort && t(`effort.${effort}` as Parameters<Translate>[0]);
  const title = [triggerLabel, label !== triggerLabel && label, detail].filter(Boolean).join(' · ');
  return { label, detail, title };
}

type LauncherProps = {
  view: MenuView;
  project: ByoProjectState;
  hostedAgents: readonly ProjectAgentConfig[];
  dark: boolean;
  selectedModel: string | null;
  onSelectHosted: (id: string | null) => void;
  onSelectCli: (cli: CliProviderId) => void;
  onSelectModel: (id: string | null) => void;
  onSelectEffort: (effort: string) => void;
  onRefresh: () => void;
  onClose: () => void;
};

function LauncherAgentRail({ view, project, hostedAgents, dark, onSelectHosted, onSelectCli }: LauncherProps) {
  const { t } = useAdeI18n();
  const hosted = hostedAgents.length ? hostedAgents : [{ id: null, name: t('picker.puppyoneAgent') }];
  const clis = CLI_CATALOG.filter(entry => !project.discovered || project.catalog.includes(entry.id));
  return <div className="ade-launcher-agents">
    {hosted.map(agent => {
      const active = !view.byo && agent.id === (view.activeHosted?.id ?? null);
      return <button type="button" key={agent.id ?? 'default'} role="menuitemradio" aria-checked={active}
        title={agent.name} aria-label={agent.name} onClick={() => { if (!active) onSelectHosted(agent.id); }}>
        <AgentLauncherIcon brand="hosted" dark={dark} compact={false} lit={active} />
      </button>;
    })}
    {clis.map(entry => {
      const ready = cliReadiness(project, entry.id);
      const active = entry.id === view.byo;
      const label = [entry.label, pillText(ready, t)].join(' · ');
      return <button type="button" key={entry.id} role="menuitemradio" aria-checked={active}
        aria-label={label} title={label} disabled={ready.kind === 'not_offered'}
        onClick={() => { if (!active) onSelectCli(entry.id); }}>
        <AgentLauncherIcon brand={entry.id} dark={dark} compact={false} lit={active} />
      </button>;
    })}
  </div>;
}

function LauncherChoices(props: LauncherProps) {
  const { t, lang } = useAdeI18n();
  const { view, project, selectedModel, onSelectModel, onSelectEffort, onRefresh, onClose } = props;
  const { byo, showModels, choices } = view;
  const menu = React.useRef<HTMLDivElement>(null);
  // A centered prompt has little room above it. Desktop anchors on the
  // trigger's right edge, then slides the menu back inside the viewport.
  React.useLayoutEffect(() => {
    const el = menu.current;
    const anchor = el?.parentElement?.getBoundingClientRect();
    if (!el || !anchor) return;
    const clamp = (value: number, max: number) => Math.max(8, Math.min(value, max - 8));
    el.style.left = clamp(anchor.right - el.offsetWidth, window.innerWidth - el.offsetWidth) + 'px';
    el.style.top = clamp(anchor.bottom + 6, window.innerHeight - el.offsetHeight) + 'px';
  }, []);
  const caption = byo ? cliSubtitle(byo, project, t) : t('picker.puppyoneAgentSub');
  return <div className="ade-session-popover ade-launcher-choices" role="menu" aria-label={t('picker.model')}
    onKeyDown={walkAdeMenu} ref={menu}>
    <LauncherAgentRail {...props} />
    <div className="ade-launcher-options">
      <div className="ade-launcher-account">
        <span title={caption}>{caption}</span>
        <button type="button" className="ade-row-icon-btn" aria-label={t('picker.refresh')}
          title={t('picker.refresh')} onClick={onRefresh} disabled={project.loading}>
          <RefreshCw size={12} className={project.loading ? 'ade-spin' : undefined} />
        </button>
      </div>
      {showModels ? <MenuModelAndEffort {...choices} selectedModel={selectedModel} launcher
        onSelectModel={id => { onSelectModel(id); onClose(); }} onSelectEffort={onSelectEffort} />
        : byo && <div className="ade-session-popover-caption">{pillText(cliReadiness(project, byo), t)}</div>}
      {project.lastError && <div className="ade-launcher-model-status" role="status">
        {byoErrorText(project.lastError, lang)}
      </div>}
    </div>
  </div>;
}

export function ComposerSessionMenu({
  launcher = false,
  projectId,
  dark,
  open,
  hostedAgents,
  providerKind,
  selectedAgentId,
  selectedCli,
  selectedModel,
  reasoningEffort,
  onToggle,
  onClose,
  onSelectHosted,
  onSelectCli,
  onSelectModel,
  onSelectReasoningEffort,
}: {
  launcher?: boolean;
  projectId: string | undefined;
  dark: boolean;
  open: boolean;
  hostedAgents: readonly ProjectAgentConfig[];
  providerKind: 'hosted' | 'byo';
  selectedAgentId: string | null;
  selectedCli: CliProviderId | null;
  selectedModel: string | null;
  reasoningEffort: string | null;
  onToggle: () => void;
  onClose: () => void;
  onSelectHosted: (agentId: string | null) => void;
  onSelectCli: (cli: CliProviderId) => void;
  onSelectModel: (model: string | null) => void;
  onSelectReasoningEffort: (effort: string) => void;
}) {
  const { t } = useAdeI18n();
  const byoStore = useByoStore();
  const project = useByoProject(projectId, open || providerKind === 'byo');
  const { inference } = useDeployment();
  // Outside managed inference, a sleeping Server has no model catalog to advertise.
  const view = sessionMenuView({
    project: inference !== 'managed' && !project.hostedModels
      ? { ...project, hostedModels: [] }
      : project,
    launcher,
    hostedAgents,
    byo: providerKind === 'byo' ? selectedCli : null,
    selectedAgentId,
    selectedModel,
    reasoningEffort,
    t,
  });
  const { byo, activeHosted, choices, showModels } = view;
  const { label, detail, title } = pickerSummary(view, launcher, t);
  const refresh = () => { if (projectId) void byoStore.refresh(projectId, { force: true }); };
  const chooseCli = (next: CliProviderId) => {
    onSelectCli(next);
    if (cliReadiness(project, next).kind !== 'ready') onClose();
  };

  return (
    <div className="ade-session-menu-anchor">
      <button
        type="button"
        className="ade-session-trigger"
        aria-haspopup="menu"
        aria-expanded={open}
        title={title}
        data-open={open ? 'true' : 'false'}
        onClick={onToggle}
      >
        <AgentLauncherIcon brand={byo ?? 'hosted'} dark={dark} compact lit={open} />
        <span className="ade-session-trigger-label">{label}</span>
        {detail && <span className="ade-session-trigger-model">{detail}</span>}
        <ChevronDown size={12} strokeWidth={2} />
      </button>

      {open && launcher && (
        <LauncherChoices view={view} project={project} hostedAgents={hostedAgents} dark={dark}
          selectedModel={selectedModel} onSelectHosted={onSelectHosted} onSelectCli={chooseCli}
          onSelectModel={onSelectModel} onSelectEffort={onSelectReasoningEffort} onRefresh={refresh} onClose={onClose} />
      )}
      {open && !launcher && (
        <div className="ade-session-popover ade-session-popover-wide" role="menu">
          <MenuHostedRows
            hostedAgents={hostedAgents}
            dark={dark}
            active={!byo}
            activeHostedId={activeHosted?.id ?? null}
            onSelect={id => {
              onSelectHosted(id);
              onClose();
            }}
          />
          <div className="ade-menu-divider" />
          <MenuCliRows
            project={project}
            dark={dark}
            activeCli={byo}
            onSelect={chooseCli}
            onRefresh={refresh}
          />
          {showModels && (
            <>
              <div className="ade-menu-divider" />
              <MenuModelAndEffort
                models={choices.models}
                selectedModel={selectedModel}
                efforts={choices.efforts}
                effort={choices.effort}
                onSelectModel={onSelectModel}
                onSelectEffort={onSelectReasoningEffort}
              />
            </>
          )}
        </div>
      )}
    </div>
  );
}

function StripLine({ busy, children }: { busy?: boolean; children: React.ReactNode }) {
  return (
    <div className="ade-byo-strip-line">
      {busy && <AdeSpinner size={11} ariaLabel="" />}
      <span>{children}</span>
    </div>
  );
}

interface StripContext {
  projectId: string;
  cli: CliProviderId;
  params: { agent: string; account: string; computer: string };
  queued: boolean;
  error: string | null;
  t: Translate;
}

function RetryButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" className="ade-btn ade-btn-secondary" onClick={onClick}>
      <RefreshCw size={12} />
      <span>{label}</span>
    </button>
  );
}

function SignInCard({ ctx, expired, setup }: { ctx: StripContext; expired: boolean; setup: boolean }) {
  const byoStore = useByoStore();
  const { t, params, cli, projectId } = ctx;
  const signInTitle = expired ? 'byo.signedOutTitle' : 'byo.firstUseTitle';
  return (
    <>
      <div className="ade-byo-setup-title">
        <AgentLauncherIcon brand={cli} dark={false} compact lit />
        <span>{t(setup ? 'byo.setupTitle' : signInTitle, params)}</span>
      </div>
      <p className="ade-byo-auth-note">{t('byo.signInDesktopTerminal', params)}</p>
      <div className="ade-byo-code-row">
        <RetryButton label={t('picker.refresh')} onClick={() => void byoStore.refresh(projectId, { force: true })} />
        {ctx.queued && <span className="ade-byo-auth-note">{t('byo.status.thenSend')}</span>}
      </div>
    </>
  );
}

function StripBody({ ctx, readiness }: { ctx: StripContext; readiness: CliReadiness }) {
  const byoStore = useByoStore();
  const { t, params, projectId } = ctx;
  const thenSend = ctx.queued ? ` · ${t('byo.status.thenSend')}` : '';
  switch (readiness.kind) {
    case 'preparing':
      return <StripLine busy>{t('byo.status.checking', params) + thenSend}</StripLine>;
    case 'signing_out':
      return <StripLine busy>{t('byo.status.signingOut', params)}</StripLine>;
    case 'not_offered':
    case 'no_models':
      return (
        <div className="ade-byo-strip-row">
          <StripLine>{t(readiness.kind === 'not_offered' ? 'byo.status.notOffered' : 'byo.status.noModels', params)}</StripLine>
          <RetryButton label={t('picker.refresh')} onClick={() => void byoStore.refresh(projectId, { force: true })} />
        </div>
      );
    case 'failed':
      return (
        <div className="ade-byo-strip-row">
          <StripLine>{t('byo.status.failed', { ...params, reason: ctx.error ?? readiness.message })}</StripLine>
          <RetryButton
            label={t('retry')}
            onClick={() => {
              byoStore.clearError(projectId);
              void byoStore.refresh(projectId, { force: true });
            }}
          />
        </div>
      );
    case 'needs_setup':
    case 'needs_sign_in':
    case 'signing_in':
      return (
        <SignInCard
          ctx={ctx}
          setup={readiness.kind === 'needs_setup'}
          expired={readiness.kind === 'needs_sign_in' && readiness.expired}
        />
      );
    default:
      return null;
  }
}

/**
 * The strip above the composer while the picked CLI isn't ready: what's
 * happening, or the one sign-in step. Nothing once it's ready.
 */
export function ByoStatusStrip({
  projectId,
  cli,
  computerName,
  queued,
  onDismissQueued,
}: {
  projectId: string;
  cli: CliProviderId;
  computerName: string | null;
  queued: boolean;
  onDismissQueued?: () => void;
}) {
  const { t, lang } = useAdeI18n();
  const project = useByoProject(projectId, true);
  const readiness = cliReadiness(project, cli);
  if (readiness.kind === 'ready') return null;
  const entry = cliEntry(cli);
  const ctx: StripContext = {
    projectId,
    cli,
    queued,
    t,
    error: project.lastError ? byoErrorText(project.lastError, lang) : null,
    params: { agent: entry.label, account: entry.account, computer: computerName?.trim() || t('byo.thisComputer') },
  };
  const dismissable = queued && onDismissQueued;
  return (
    <div className="ade-byo-setup-card" role="status" data-readiness={readiness.kind}>
      <StripBody ctx={ctx} readiness={readiness} />
      {ctx.error && readiness.kind === 'signing_in' && <div className="ade-boot-error">{ctx.error}</div>}
      {dismissable && (
        <button type="button" className="ade-icon-close-22 ade-byo-strip-close" aria-label={t('close')} onClick={onDismissQueued}>
          <X size={12} />
        </button>
      )}
    </div>
  );
}
