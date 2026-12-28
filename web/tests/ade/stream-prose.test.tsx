import React from 'react';
import { act, render } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { ReplyMarkdown, stableCuts } from '@/features/ade/bench/ReplyMarkdown';
import { StreamingProse } from '@/features/ade/bench/StreamingProse';

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

const noop = () => {};
const renderReply = (text: string, streaming: boolean) => <ReplyMarkdown text={text} dark projectId=""
  streaming={streaming} onOpenFile={noop} onOpenHtmlArtifact={noop} />;

it('keeps block structure intact while the last paragraph grows', () => {
  const large = '段落内容 Mixed text '.repeat(36);
  const preface = large + '\n\n';
  const blocks = [
    '1. ' + large + '\n\n   - nested\n\n2. tail',
    '~~~ts\n' + large + '\n\n# this stays code\n~~~',
    '| name | value |\n| --- | --- |\n| 中文 | ' + large + '|\n| last | 1 |',
    '> ' + large + '\n>\n> more',
  ];
  const prefix = [preface.trim(), ...blocks, 'final paragraph'].join('\n\n') + '\n\n';
  const cuts = stableCuts(prefix);
  expect(cuts.length).toBeGreaterThan(1);
  for (const block of blocks) {
    const pos = prefix.indexOf(block);
    expect(cuts.some(i => pos < i && i < pos + block.length)).toBe(false);
  }
  const view = render(renderReply(prefix + '你', true));
  const code = view.container.querySelector('pre');
  expect(code?.textContent).toContain('# this stays code');
  view.rerender(renderReply(prefix + '你好🌊', true));
  expect(view.container.querySelector('pre')).toBe(code);
  expect(view.container.querySelector('ol ul')).toBeTruthy();
  expect(view.container.querySelectorAll('tbody tr')).toHaveLength(2);
  const before = view.container.textContent?.replace(/\s/g, '');
  view.rerender(renderReply(prefix + '你好🌊', false));
  expect(view.container.textContent?.replace(/\s/g, '')).toBe(before);
  expect(stableCuts(prefix + '[link]: https://example.invalid\n')).toEqual([]);
  expect(stableCuts(prefix + '[^1]: note\n')).toEqual([]);
});

it('primes existing text, unfolds growth and settles without clipping on resize or completion', () => {
  vi.useFakeTimers();
  let observe!: (entries: Partial<ResizeObserverEntry>[]) => void;
  const disconnect = vi.fn();
  vi.stubGlobal('ResizeObserver', class {
    constructor(cb: typeof observe) { observe = cb; }
    observe() {}
    disconnect = disconnect;
  });
  const measure = (blockSize: number, inlineSize = 540) => observe([{ borderBoxSize: [{ blockSize, inlineSize }] }]);
  const prose = (streaming: boolean) => <StreamingProse streaming={streaming}><p>已加载</p></StreamingProse>;
  const view = render(prose(true));
  const box = view.container.firstElementChild as HTMLElement;
  measure(80);
  expect(box.style.maxHeight).toBe('80px');
  expect(box.style.height).toBe('');
  measure(200);
  expect(box.style.maxHeight).toBe('');
  expect(box.style.height).toBe('80px');
  act(() => vi.advanceTimersByTime(80));
  expect(parseFloat(box.style.height)).toBeGreaterThan(80);
  expect(parseFloat(box.style.height)).toBeLessThan(200);
  measure(250, 400);
  expect(box.style.height).toBe('');
  measure(800, 400);
  view.rerender(prose(false));
  act(() => vi.advanceTimersByTime(365));
  expect(box.style.height).toBe('');
  expect(box.style.maxHeight).toBe('');
  expect(box.style.maskImage).toBe('');
  expect(disconnect).toHaveBeenCalled();
});

it('does not animate restored history or reduced-motion users', () => {
  const observer = vi.fn();
  vi.stubGlobal('ResizeObserver', observer);
  const view = render(<StreamingProse streaming={false}>history</StreamingProse>);
  vi.stubGlobal('matchMedia', () => ({ matches: true }));
  view.rerender(<StreamingProse streaming>current text</StreamingProse>);
  expect(observer).not.toHaveBeenCalled();
  expect(view.container.textContent).toBe('current text');
});
