'use client';

import { useEffect, useState } from 'react';
import { readWorkspacePlan, type WorkspacePlan } from '@/client/application/projects/plan';
import { useDeployment } from '@/contexts/Deployment';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeI18n } from '../i18n';
import { planName } from './WorkspaceSwitcher';

function workspaceTitle(org: ReturnType<typeof useAdeRuntime>['currentOrg']) {
  return planName(org?.billing_plan_id ?? org?.plan);
}

function planEligible(billing: boolean, org?: string | null, user?: string | null, role?: string | null) {
  return billing && !!org && !!user && (!role || role === 'owner');
}

const titles = { free: 'Free', pro: 'Pro', team: 'Team' };

export function useWorkspacePlan(request: boolean) {
  const { currentOrg: org, userId } = useAdeRuntime();
  const { billing } = useDeployment();
  const id = org?.id;
  const eligible = planEligible(billing, id, userId, org?.role);
  const [result, setResult] = useState<{
    scope: string;
    plan: WorkspacePlan | null;
    error?: boolean;
  }>();
  const [revision, setRevision] = useState(0);
  const scope = JSON.stringify([userId, id, org?.role, revision]);
  const enabled = request && eligible;
  useEffect(() => {
    if (!enabled || !userId || !id) return;
    const abort = new AbortController();
    readWorkspacePlan(userId, id, abort.signal).then(plan => {
      if (!abort.signal.aborted) setResult({ scope, plan });
    }).catch(() => {
      if (!abort.signal.aborted) setResult({ scope, plan: null, error: true });
    });
    return () => abort.abort();
  }, [enabled, scope, userId, id]);
  const current = enabled && result?.scope === scope ? result : null;
  const plan = current?.plan;
  const title = plan ? titles[plan.plan] : workspaceTitle(org);
  return {
    visible: eligible && (current && !current.error ? !!plan : org?.role === 'owner'),
    title: billing ? title : null,
    plan, loading: enabled && !current, error: current?.error,
    refresh: () => setRevision(value => value + 1),
  };
}

/** Keep the last minute visible and warn at 20%, as in Desktop's hours.rs. */
export function PlanDetails({ plan, manage }: { plan: WorkspacePlan; manage?: () => void }) {
  const { lang, t } = useAdeI18n();
  const { offer, hours, paymentFailed } = plan;
  const fraction = hours ? hours.remaining / hours.total : 1;
  const filled = fraction > 0 ? Math.max(1, Math.round(fraction * 40)) : 0;
  const number = new Intl.NumberFormat(lang, { maximumFractionDigits: 1 });
  const reset = hours?.reset ? new Date(hours.reset) : null;
  const label = hours && (hours.remaining === 0 ? t('settings.menu.empty') : t('settings.menu.hours', {
    left: number.format(hours.remaining), total: number.format(hours.total),
  }));
  const action = (text: string) => manage && (
    <button type="button" role="menuitem" className="ade-settings-action" onClick={manage}>{text}</button>
  );
  if (!hours && !offer && !paymentFailed) return null;
  return (
    <div className="ade-plan-reading" data-low={fraction <= 0.2}>
      {hours && <>
        <div className="ade-plan-caption">
          <span>{label}</span>
          {reset && !Number.isNaN(reset.valueOf()) && <small>{t('settings.reset', {
            date: reset.toLocaleDateString(lang, { month: 'short', day: 'numeric' }),
          })}</small>}
        </div>
        <div className="ade-hours-meter" role="meter" aria-label={label || undefined} aria-valuenow={hours.remaining}
          aria-valuemin={0} aria-valuemax={hours.total}>
          {Array.from({ length: 40 }, (_, i) => <i key={i} data-filled={i < filled} />)}
        </div>
        {hours.remaining === 0 && <small>{t('settings.localAgents')}</small>}
      </>}
      {paymentFailed ? <div className="ade-plan-offer" data-alert="true">
        <span>{t('settings.menu.paymentFailed')}</span>
        {action(t('settings.menu.checkPayment'))}
      </div> : offer && <div className="ade-plan-offer">
        <div>
          <span>Pro</span>
          <small>{t('settings.menu.price', { amount: new Intl.NumberFormat(lang, {
            currency: offer.currency, style: 'currency', minimumFractionDigits: 0, maximumFractionDigits: 2,
          }).format(offer.cents / 100) })}</small>
          {action(t('settings.menu.upgrade'))}
        </div>
        <small>{t('settings.menu.offer', { hours: number.format(offer.hours) })}</small>
      </div>}
    </div>
  );
}

export function PlanPage({ state }: { state: ReturnType<typeof useWorkspacePlan> }) {
  const { t } = useAdeI18n();
  if (state.loading) return <p role="status">{t('settings.busy')}</p>;
  if (!state.visible && !state.error) return <p>{t('settings.denied')}</p>;
  return (
    <div className="ade-settings-plan">
      {state.title && <h3>{state.title}</h3>}
      {state.plan && <PlanDetails plan={state.plan} />}
      {state.error && <p role="alert">{t('settings.billingError')}</p>}
      <p>{t('settings.billingHelp')}</p>
      <button className="ade-settings-action" type="button" onClick={state.refresh}>{t('settings.refresh')}</button>
    </div>
  );
}
