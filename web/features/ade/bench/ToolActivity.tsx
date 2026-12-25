'use client';

import { memo, useState, type ReactNode } from 'react';
import {
  ChevronRight, CircleAlert, Compass, FilePlus2, FileText, Folder, Globe2, Pencil, Search, Terminal, Wrench,
} from 'lucide-react';
import { useAdeI18n } from '../i18n';
import { DisclosureReveal } from '../motion/motionPrimitives';
import { ToolExpandedDetail } from './AdeTranscriptParts';
import { ViewedImagesStrip } from './AdeTranscriptExtras';
import { running, segments, workGroups, workSummary, type ToolStep } from './toolSteps';
import type { Progress } from './useToolProgress';

const icons = {
  command: Terminal, read: FileText, list: Folder, search: Search, edit: Pencil,
  write: FilePlus2, fetch: Globe2, other: Wrench, explore: Compass, issue: CircleAlert,
};

type ActivityProps = {
  steps: ToolStep[];
  progress?: Progress;
  onOpenFile?: (path: string) => void;
};

type Translate = ReturnType<typeof useAdeI18n>['t'];
type Label = {
  title: string;
  icon?: keyof typeof icons;
  subject?: string;
  more?: string;
  moving?: boolean;
  source?: string;
  accessible?: string;
};

function stepLabel(step: ToolStep, t: Translate, focus?: string): Label {
  const { kind, name, issue, subject, compacting } = step;
  const moving = focus === step.call_id;
  const source = name !== subject && name.length <= 32 ? name : undefined;
  if (issue) return { title: t(`tr.${issue}`), subject: subject || name, icon: 'issue', source };
  if (compacting || kind === 'other') return { title: name || t('tr.operation'), subject, icon: kind, moving };
  if (step.state === 'pending') return { title: t('tr.working'), subject, icon: kind };
  const title = t(`tr.step.${kind}.${running(step) ? 'active' : 'done'}`);
  // Keep the original short tool identifier accessible, never repeat a command as a title.
  return { title, subject, icon: kind, moving, source };
}

function workLabel(steps: ToolStep[], t: Translate, open: boolean, progress?: Progress): Label {
  const alert = steps.find(step => step.issue);
  if (alert?.issue) {
    if (open && steps.length > 1) return { title: t(`tr.${alert.issue}`) };
    return stepLabel(alert, t);
  }
  const focus = progress?.focus && steps.find(step => step.call_id === progress.focus);
  const first = steps[0];
  if (steps.length === 1) {
    const quiet = progress && !focus && !open && !first.compacting && !progress.counted.has(first.call_id);
    return quiet ? { title: t('tr.working'),
      accessible: running(first) ? t('tr.runningTool', { tool: first.name }) : undefined } : stepLabel(first, t, progress?.focus);
  }
  if (!open && focus && progress) {
    const more = progress.concurrent > 1 ? t('tr.moreSteps', { n: progress.concurrent - 1 }) : undefined;
    return { ...stepLabel(focus, t, progress.focus), more };
  }
  return { title: workSummary(steps, t, progress?.counted) };
}

function Disclosure({ label, steps, open, toggle, nested, children }: {
  label: Label; steps: ToolStep[]; open: boolean; toggle: () => void; nested?: boolean; children: ReactNode;
}) {
  const Icon = label.icon && icons[label.icon];
  const summary = !Icon;
  return <div className="ade-tool-step" data-nested={nested}>
    <button type="button" className="ade-tool-step-row" aria-expanded={open} data-expanded={open}
      data-summary={summary} data-issue={label.icon === 'issue'} onClick={toggle}
      aria-label={label.accessible ?? (label.source
        ? [label.title, label.subject, label.more, `(${label.source})`].filter(Boolean).join(' ') : undefined)}>
      {Icon && <span className="ade-tool-glyph"><Icon size={14} strokeWidth={1.65} aria-hidden /></span>}
      <span className="ade-tool-action" data-running={label.moving}>{label.title}</span>
      {label.subject && <span className="ade-tool-subject" data-code={label.icon === 'command'}>{label.subject}</span>}
      {label.more && <span className="ade-tool-more">{label.more}</span>}
      <span className="ade-tool-chevron" data-expanded={open}>
        <ChevronRight size={summary ? 13 : 14} strokeWidth={1.7} aria-hidden />
      </span>
    </button>
    <DisclosureReveal open={open}>{children}</DisclosureReveal>
    {(!open || steps.length === 1) && <ViewedImagesStrip tools={steps} />}
  </div>;
}

// One state owner per adjacent group. Keep individual selections by call ID
// when live calls settle, join a group, or the parent closes and unmounts them.
function WorkGroup({ steps, progress, onOpenFile, t }: ActivityProps & { t: Translate }) {
  const [expanded, setExpanded] = useState(new Set<string>());
  function toggle(...keys: string[]) {
    return () => setExpanded(prev => {
      const next = new Set(prev);
      for (const key of keys) if (!next.delete(key)) next.add(key);
      return next;
    });
  }
  const first = steps[0];
  const single = steps.length === 1;
  const open = expanded.has('work');
  return <Disclosure steps={steps} label={workLabel(steps, t, open, progress)} open={open}
    toggle={single ? toggle('work', 'step:' + first.call_id) : toggle('work')}>
    {single ? <ToolExpandedDetail tool={first} onOpenFile={onOpenFile}
      full={expanded.has('output:' + first.call_id)} toggleFull={toggle('output:' + first.call_id)} /> :
      <History steps={steps} progress={progress} expanded={expanded} toggle={toggle} onOpenFile={onOpenFile} t={t} />}
  </Disclosure>;
}

function History({ steps, progress, expanded, toggle, onOpenFile, t }: ActivityProps & {
  expanded: Set<string>; toggle: (key: string) => () => void; t: Translate;
}) {
  const row = (step: ToolStep, nested = false) => {
    const key = 'step:' + step.call_id;
    return <Disclosure key={key} label={stepLabel(step, t, progress?.focus)} nested={nested} steps={[step]}
      open={expanded.has(key)} toggle={toggle(key)}>
      <ToolExpandedDetail tool={step} onOpenFile={onOpenFile}
        full={expanded.has('output:' + step.call_id)} toggleFull={toggle('output:' + step.call_id)} />
    </Disclosure>;
  };
  return <div className="ade-tool-history">{segments(steps).map(group => {
    const first = group[0];
    if (group.length === 1) return row(first);
    const key = 'segment:' + first.call_id;
    const label: Label = { title: workSummary(group, t), icon: first.kind === 'command' ? 'command' : 'explore' };
    return <Disclosure key={key} label={label} steps={group} open={expanded.has(key)} toggle={toggle(key)}>
      <div className="ade-tool-nested">{group.map(step => row(step, true))}</div>
    </Disclosure>;
  })}</div>;
}

export const ToolActivity = memo(function ToolActivity({ steps, progress, onOpenFile }: ActivityProps) {
  const { t } = useAdeI18n();
  const groups = workGroups(steps);
  if (!groups.length) return null;
  return <div className="ade-tool-group">
    {groups.map(group => <WorkGroup key={group[0].call_id} steps={group} t={t}
      progress={progress} onOpenFile={onOpenFile} />)}
  </div>;
}, (prev, next) => prev.progress === next.progress && prev.onOpenFile === next.onOpenFile
  && prev.steps.length === next.steps.length && prev.steps.every((step, index) => step === next.steps[index]));
