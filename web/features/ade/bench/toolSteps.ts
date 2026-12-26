import type { AgentTool } from '@/client/application/agent/types';
import { toolState } from '@/client/application/agent/toolState';
import type { useAdeI18n } from '../i18n';

type Translate = ReturnType<typeof useAdeI18n>['t'];
type Kind = 'command' | 'read' | 'list' | 'search' | 'edit' | 'write' | 'fetch' | 'other';
type Issue = 'failed' | 'waitingApproval' | 'stopped' | 'unconfirmed' | 'blocked';
export type ToolStep = AgentTool & {
  kind: Kind; issue?: Issue; background: boolean; compacting: boolean;
  command: string; path: string; changes: string[]; subject: string;
};
type Fields = Record<string, unknown>;
const record = (v: unknown): Fields => v && typeof v === 'object' ? v as Fields : {};
const first = (...values: unknown[]) => values.find((s): s is string => typeof s === 'string' && !!s.trim())?.trim() ?? '';

// The Server's name may be a full command line. Prefer the same structured
// identifiers as activity_presentation.rs, never substring-match the label.
const ids = new Map<string, Kind>();
function aliases(kind: Kind, names: string) {
  for (const id of names.split(' ')) ids.set(id, kind);
}
aliases('command', 'bash shell command exec terminal run_command runcommand execute_command executecommand bash_command shell_command exec_command powershell');
aliases('read', 'read cat head tail read_file readfile view view_file viewfile open_file openfile get_file getfile');
aliases('list', 'list ls dir list_dir listdir list_files listfiles list_directory listdirectory readdir read_dir');
aliases('search', 'glob find fd find_files findfiles find_by_name grep rg ripgrep grep_search grepsearch file_search filesearch code_search codesearch search websearch web_search');
aliases('write', 'write write_file writefile create_file createfile save_file savefile');
aliases('edit', 'edit apply_patch patch file-change file_change edit_file editfile replace str_replace str_replace_editor str_replace_based_edit_tool multi_edit multiedit update_file updatefile');
aliases('fetch', 'fetch webfetch web_fetch browse fetch_url fetchurl');

function issueFor(tool: AgentTool, state: AgentTool['state'], active: boolean, stopped: boolean): Issue | undefined {
  const d = tool.input;
  const m = record(d.metadata);
  const result = tool.result?.details;
  const exit = [d.exitCode, d.exit_code, d.exit, m.exitCode, m.exit_code, m.exit, m.code, result?.exitCode, result?.exit_code]
    .find(n => typeof n === 'number' && Number.isFinite(n));
  if (tool.result?.isError || state === 'failed') return 'failed';
  if (state === 'completed') return exit ? 'failed' : undefined;
  if (state === 'rejected') return 'stopped';
  if (state === 'unknown') return 'unconfirmed';
  if (!active) return stopped ? 'stopped' : 'unconfirmed';
  if (state === 'waiting') return 'waitingApproval';
  if (state === 'blocked') return 'blocked';
}

// Show the command inside a shell launcher. The detail and Copy action
// always use the original command, including its quoting and shell flags.
function commandPreview(command: string) {
  const body = command.replace(/^(?:\/\S+\/)?(?:zsh|bash|sh)\s+-lc\s+|^(?:"[^"]*\\)?(?:powershell|pwsh)(?:\.exe)?"?\s+-command\s+/i, '');
  if (body === command) return command;
  return body.replace(/^(["'])([\s\S]*)\1$/, '$2').trim() || command;
}

function stepFor(tool: AgentTool, active: boolean, stopped: boolean): ToolStep {
  const d = tool.input;
  const input = record(d.input);
  const meta = record(d.metadata);
  const state = toolState(tool.state);
  const issue = issueFor(tool, state, active, stopped);
  const id = first(d.tool, d.toolName, tool.name).toLowerCase();
  const command = first(d.command, input.command, input.cmd, d.cmd, meta.command);
  const origin = tool.origin?.kind ?? d.kind;
  let kind: Kind = ids.get(id) ?? 'other';
  if (origin === 'command' || (command && !d.tool && kind === 'other')) kind = 'command';
  if (origin === 'file-change' && kind !== 'write') kind = 'edit';
  const changes = Array.isArray(d.changes) ? d.changes.slice(0, 100).map(record)
    .map(c => first(c.path, c.file, c.filepath)).filter(Boolean) : [];
  const path = first(d.path, d.file_path, d.filePath, d.file, input.path, input.file, input.filepath,
    input.file_path, input.filePath, changes[0], d.target);
  const subject = kind === 'command' ? commandPreview(command || tool.name)
    : first(d.pattern, input.pattern, d.query, input.query, path, d.url, input.url, d.description);
  const compacting = [d.tool, d.kind, d.description, input.action, tool.name].some(value =>
    typeof value === 'string' && /^(?:context-)?compaction$|compact(?:ed|ing|ion)?\s+(?:the\s+)?context|context\s+compact/i.test(value));
  return { ...tool, state, kind, issue, command, path, changes, subject, compacting,
    background: !issue && (d.kind === 'hook' || d.tool === 'hook') };
}

// Filter notices and dock-only requests before splitting Markdown. The original
// run and its approval IDs remain intact. See session_port/port.rs.
export function transcriptSteps(tools: readonly AgentTool[], active: boolean, stopped = false): ToolStep[] {
  return tools.filter(tool => {
    const d = tool.input;
    if (tool.origin?.kind === 'permission') return false;
    if (tool.result?.isError) return true;
    const evidence = tool.result?.content?.some(p => p.text || p.data);
    if (tool.state === 'waiting') return !tool.origin?.approval || evidence;
    if (!tool.origin && !tool.name.trim() && !evidence && d.boundary === true && d.delta === ''
      && !['tool', 'command', 'input', 'path'].some(key => key in d)) return false;
    return !(tool.call_id.startsWith('hook:') && d.kind === 'hook'
      && ['executing', 'completed', 'rejected'].includes(tool.state)
      && ['userPromptSubmit', 'stop', 'interrupt'].includes(first(record(d.metadata).hookEvent)));
  }).map(tool => stepFor(tool, active, stopped));
}

export const running = (step: ToolStep) => !step.issue && (step.state === 'executing' || step.state === 'approved');
const bucket = ({ kind }: ToolStep) => {
  if (kind === 'command') return 'command';
  if (kind === 'read' || kind === 'list' || kind === 'search') return 'explore';
  return null;
};

/** Rust group_agent_tool_rows: a text part already delimits this run. */
export function workGroups(steps: ToolStep[]) {
  const groups: ToolStep[][] = [];
  for (const step of steps) {
    const prev = groups.at(-1);
    if (!prev || prev.length === 64 || prev[0].compacting || step.compacting) groups.push([step]);
    else prev.push(step);
  }
  return groups.filter(group => group.some(step => !step.background));
}

/** Only a mixed group needs a second level of folding. */
export function segments(steps: ToolStep[]) {
  const firstBucket = bucket(steps[0]);
  if (firstBucket && steps.every(step => bucket(step) === firstBucket)) return steps.map(step => [step]);
  const groups: ToolStep[][] = [];
  let previous = null;
  for (const step of steps) {
    const next = !step.issue && step.state === 'completed' ? bucket(step) : null;
    if (next && previous === next) groups.at(-1)!.push(step);
    else groups.push([step]);
    previous = next;
  }
  return groups;
}

export function changedPaths(step: ToolStep) {
  if (step.issue || step.state !== 'completed' || (step.kind !== 'edit' && step.kind !== 'write')) return [];
  if (step.changes.length) return step.changes;
  return step.path ? [step.path] : [];
}

/** agent_work_summary counts unique paths and preserves first-seen clause order. */
export function workSummary(steps: ToolStep[], t: Translate, counted?: Set<string>) {
  const settled = steps.filter(step => !step.issue && !step.background && step.state === 'completed'
    && (!counted || counted.has(step.call_id)));
  const totals = new Map<'command' | 'edit' | 'fetch' | 'other' | 'explore', number>();
  const seen = { read: new Set<string>(), list: new Set<string>(), edit: new Set<string>() };
  const counts = { read: 0, list: 0, search: 0 };
  for (const step of settled) {
    const kind = step.kind;
    if (kind === 'search' || kind === 'read' || kind === 'list') {
      if (kind === 'search' || !step.path || !seen[kind].has(step.path)) counts[kind]++;
      if (kind !== 'search' && step.path) seen[kind].add(step.path);
      totals.set('explore', 1);
    } else if (kind === 'edit' || kind === 'write') {
      const paths = changedPaths(step);
      const before = seen.edit.size;
      paths.forEach(path => seen.edit.add(path));
      totals.set('edit', (totals.get('edit') ?? 0) + (paths.length ? seen.edit.size - before : 1));
    } else totals.set(kind, (totals.get(kind) ?? 0) + 1);
  }
  const clauses = Array.from(totals, ([kind, n]) => {
    if (kind !== 'explore') return t(`tr.summary.${kind}.${n === 1 ? 'one' : 'many'}`, { n });
    const items = (['list', 'read', 'search'] as const).filter(k => counts[k])
      .map(k => t(`tr.summary.${k}.${counts[k] === 1 ? 'one' : 'many'}`, { n: counts[k] }));
    return t('tr.summary.explore', { items: items.join(t('tr.summary.listSeparator')) });
  });
  const text = clauses.join(t('tr.summary.separator'));
  return text ? text[0].toUpperCase() + text.slice(1) : t('tr.working');
}
