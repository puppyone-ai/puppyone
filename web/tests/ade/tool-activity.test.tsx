import { useMemo } from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { ToolActivity } from '@/features/ade/bench/ToolActivity';
import { transcriptSteps, workGroups, workSummary } from '@/features/ade/bench/toolSteps';
import { useToolProgress } from '@/features/ade/bench/useToolProgress';
import { useTranscriptScroll } from '@/features/ade/bench/useTranscriptScroll';
import { translateAde } from '@/features/ade/i18n';
import { replyParts } from '@/client/application/agent/replyParts';
import { toolState } from '@/client/application/agent/toolState';
import type { AgentTool } from '@/client/application/agent/types';

const call = (id: string, name = 'bash', input: AgentTool['input'] = { command: id },
  state: AgentTool['state'] = 'completed'): AgentTool => ({ name, input, call_id: id, state });
const hook = call('hook:1', 'Hook · postToolUse', { kind: 'hook', tool: 'hook' });
const read = (id: string, path: string) => call(id, 'Read', { input: { filePath: path } });
const running = (id: string) => call(id, 'bash', { command: id }, 'executing');
function Work({ tools, active = false }: { tools: AgentTool[]; active?: boolean }) {
  const steps = useMemo(() => transcriptSteps(tools, active), [tools, active]);
  const progress = useToolProgress(steps, active);
  return <ToolActivity steps={steps} progress={progress} />;
}

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

it('keeps the Rust summary order, deduplicates paths, and never classifies shell arguments as tools', () => {
  const steps = transcriptSteps([read('a', 'one'), read('b', 'one'), call('s', 'grep', { pattern: 'hello' }),
    call('1', 'read this file', { tool: 'bash', command: 'cat file' }), hook,
    call('e', 'edit', { changes: [{ path: 'x' }, { path: 'y' }] }),
    call('w', 'write', { path: 'x' }), call('f', 'web_fetch', {}), call('o', 'github.fetch_logs', {})], false);
  expect(workSummary(steps, (k, p) => translateAde('en', k, p)))
    .toBe('Explored 1 file, 1 search, ran 1 command, edited 2 files, fetched 1 page, used 1 tool');
  expect(workSummary(steps, (k, p) => translateAde('zh', k, p)))
    .toBe('查看了 1 个文件、1 次搜索，运行了 1 条命令，编辑了 2 个文件，获取了 1 个网页，使用了 1 个工具');
});

it('folds a mixed batch once, nests only eligible runs and restores open evidence by call id', () => {
  const { container } = render(<Work tools={[call('first'), call('second'), hook, read('a', 'a'), read('b', 'b'),
    call('write', 'write_file', { path: 'x' })]} />);
  const fold = screen.getByRole('button', { name: 'Ran 2 commands, explored 2 files, edited 1 file' });
  expect(screen.getAllByRole('button')).toHaveLength(1);
  fireEvent.click(fold);
  expect(screen.getByText('Hook · postToolUse')).toBeTruthy();
  expect(screen.getByText('Explored 2 files')).toBeTruthy();
  expect(container.querySelector('.ade-tool-detail')).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Ran 2 commands' }));
  fireEvent.click(screen.getByRole('button', { name: /Ran first/ }));
  expect(screen.getByText('$ first')).toBeTruthy();
  fireEvent.click(fold);
  expect(container.querySelector('.ade-tool-history')).toBeNull();
  fireEvent.click(fold);
  expect(screen.getByText('$ first')).toBeTruthy();
});

it('keeps a manually opened single step inspectable as more operations arrive', () => {
  const { rerender } = render(<Work tools={[call('a')]} active />);
  fireEvent.click(screen.getByRole('button'));
  rerender(<Work tools={[call('a'), running('b')]} active />);
  expect(screen.getByText('$ a')).toBeTruthy();
  expect(document.querySelectorAll('.ade-tool-history .ade-tool-step-row')).toHaveLength(2);
  rerender(<Work tools={[call('a'), call('b')]} />);
  expect(screen.getByText('$ a')).toBeTruthy();
  expect(screen.getByText('Ran 2 commands')).toBeTruthy();
});

it('uses one stable row and promotes only the oldest running operation at 300ms', () => {
  vi.useFakeTimers();
  const view = render(<Work tools={[call('a'), running('b'), running('c')]} active />);
  const fold = screen.getByRole('button');
  expect(fold.textContent).toBe('Ran 1 command');
  act(() => vi.advanceTimersByTime(299));
  expect(fold.textContent).toBe('Ran 1 command');
  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByRole('button')).toBe(fold);
  expect(fold.textContent).toBe('Runningb+1 more');
  fireEvent.click(fold);
  expect(view.container.querySelectorAll('[data-running="true"]')).toHaveLength(1);
  view.rerender(<Work tools={[call('a'), call('b'), running('c')]} active />);
  expect(view.container.querySelector('[data-running="true"]')?.parentElement?.textContent).toContain('c');
  fireEvent.click(fold);
  view.rerender(<Work tools={[call('a'), call('b'), call('c')]} />);
  expect(screen.getByRole('button')).toBe(fold);
  expect(fold.textContent).toBe('Ran 3 commands');
  expect(vi.getTimerCount()).toBe(0);
});

it('coalesces completion bursts, flushes even if the stream goes quiet, and never delays issues', () => {
  vi.useFakeTimers();
  const view = render(<Work active tools={[call('a'), running('b')]} />);
  act(() => vi.advanceTimersByTime(30));
  view.rerender(<Work active tools={[call('a'), call('b')]} />);
  expect(screen.getByText('Ran 1 command')).toBeTruthy();
  act(() => vi.advanceTimersByTime(270));
  expect(screen.getByText('Ran 2 commands')).toBeTruthy();
  view.rerender(<Work active tools={[call('a'), call('b'), call('bad', 'bash', { exitCode: 1 })]} />);
  expect(screen.getByText('Failed')).toBeTruthy();
  view.rerender(<Work active tools={[call('a'), call('wait', 'bash', {}, 'waiting')]} />);
  expect(screen.getByText('Waiting approval')).toBeTruthy();
  expect(screen.getAllByRole('button')).toHaveLength(1);
});

it('filters routine hooks but keeps failed ones, separate compaction rows and unknown results', () => {
  const compaction = call('c', 'compaction', {});
  const steps = transcriptSteps([hook, compaction, call('a'), running('b'), compaction, { ...hook, state: 'failed' }], false);
  expect(workGroups(steps).map(group => group.map(s => s.call_id))).toEqual([['c'], ['a', 'b'], ['c'], ['hook:1']]);
  expect(steps[3].issue).toBe('unconfirmed');
  expect(steps[5].issue).toBe('failed');
  expect(transcriptSteps([running('b')], false, true)[0].issue).toBe('stopped');
  expect(['pending', 'blocked', 'interrupted', 'unknown', 'failed'].map(s => toolState(s)))
    .toEqual(['pending', 'blocked', 'rejected', 'unknown', 'failed']);
});

it('does not split Markdown on a dock-only request or group across real UTF-8 text', () => {
  const text = '猫🐶';
  const steps = transcriptSteps([{ ...call('a'), text_offset: 0 }, { ...call('b'), text_offset: 0 },
    { ...call('ask', 'bash', {}, 'waiting'), text_offset: 3, origin: { kind: 'permission' } }, call('c')], true);
  expect(replyParts(text, text, steps)).toEqual([{ tools: [steps[0], steps[1]] }, { text }, { tools: [steps[2]] }]);
});

it('shows image evidence only once while folded and leaves all steps accessible', () => {
  const result = { content: Array.from({ length: 11 }, (_, i) => ({ type: 'image', mimeType: 'image/png', data: String(i) })) };
  const { container } = render(<Work tools={[{ ...call('a'), result }, { ...call('b'), result }]} />);
  expect(container.querySelectorAll('img')).toHaveLength(8);
  fireEvent.click(screen.getByRole('button'));
  expect(container.querySelectorAll('.ade-tool-history button')).toHaveLength(2);
  expect(container.querySelectorAll('img')).toHaveLength(16);
});

it('keeps a clicked summary in view instead of following every resize to the bottom', () => {
  let resize!: () => void;
  vi.stubGlobal('ResizeObserver', class {
    constructor(callback: () => void) { resize = callback; }
    observe() {}
    disconnect() {}
  });
  function Pane() {
    const { scrollRef, handleDisclosure, atBottom } = useTranscriptScroll(undefined);
    return <div ref={scrollRef} onClickCapture={handleDisclosure} data-bottom={atBottom}>
      <Work tools={[call('a'), call('b')]} />
    </div>;
  }
  const pane = render(<Pane />).container.firstElementChild!;
  const scrollTo = vi.fn();
  let height = 300;
  Object.defineProperties(pane, { scrollTo: { value: scrollTo }, scrollHeight: { get: () => height }, clientHeight: { value: 300 } });
  const fold = screen.getByRole('button');
  fireEvent.click(fold);
  height = 460;
  act(resize);
  expect(pane.getAttribute('data-bottom')).toBe('false');
  expect(scrollTo).not.toHaveBeenCalled();
  fireEvent.click(fold);
  height = 300;
  act(resize);
  expect(pane.getAttribute('data-bottom')).toBe('true');
});

it('shortens shell launchers only in the preview and leaves the original evidence intact', () => {
  const command = String.raw`"C:\Windows\powershell.exe" -Command "Get-ChildItem"`;
  render(<Work tools={[call('id', command, { command })]} />);
  expect(screen.getByText('Get-ChildItem')).toBeTruthy();
  fireEvent.click(screen.getByRole('button'));
  expect(screen.getByText('$ ' + command)).toBeTruthy();
});

it('does not silently cut off long diffs after the preview', () => {
  const diff = Array.from({ length: 43 }, (_, i) => '+row ' + i).join('\n');
  render(<Work tools={[call('a', 'edit', { diff, path: 'test.md' })]} />);
  fireEvent.click(screen.getByRole('button'));
  expect(screen.queryByText('+row 42')).toBeNull();
  fireEvent.click(screen.getByText('Show all 43 lines'));
  expect(screen.getByText('+row 42')).toBeTruthy();
  const row = screen.getByRole('button', { name: /Edited/ });
  fireEvent.click(row);
  fireEvent.click(row);
  expect(screen.getByText('+row 42')).toBeTruthy();
  fireEvent.click(screen.getByText('Show less'));
  expect(screen.queryByText('+row 42')).toBeNull();
});

it.each([false, true])('tracks a jump to a growing live tail unless interrupted (%s)', interrupted => {
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  function Pane() {
    const { scrollRef, handleScroll, scrollToBottom, atBottom } = useTranscriptScroll(undefined);
    return <div ref={scrollRef} onScroll={handleScroll} data-bottom={atBottom}>
      <button onClick={() => scrollToBottom(true)}>Jump</button>
    </div>;
  }
  const pane = render(<Pane />).container.firstElementChild!;
  const scrollTo = vi.fn();
  let height = 1200;
  Object.defineProperties(pane, {
    scrollTo: { value: scrollTo }, scrollHeight: { get: () => height }, clientHeight: { value: 300 },
  });
  pane.scrollTop = 80;
  fireEvent.scroll(pane);
  fireEvent.click(screen.getByText('Jump'));
  expect(scrollTo).toHaveBeenCalledWith({ top: 1200, behavior: 'smooth' });
  height += 180;
  if (interrupted) fireEvent.wheel(pane);
  pane.scrollTop = 900;
  fireEvent.scroll(pane);
  expect(pane.getAttribute('data-bottom')).toBe(String(!interrupted));
  if (interrupted) expect(scrollTo).toHaveBeenCalledOnce();
  else expect(scrollTo).toHaveBeenCalledWith({ top: height, behavior: 'auto' });
});
