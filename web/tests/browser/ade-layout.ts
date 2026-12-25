/** Run inside the rendered fixture. Check actual painted positions, not jsdom dimensions. */
export async function checkLayout() {
  await document.fonts.ready;
  await new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  const failures: string[] = [];
  const params = new URLSearchParams(location.search);
  const panes = [...document.querySelectorAll<HTMLElement>('.ade-pane')];
  const count = params.has('split') ? 2 : 1;
  if (panes.length !== count) failures.push(`Expected ${count} panes, found ${panes.length}`);
  checkTheme(params, failures);
  for (const [index, pane] of panes.entries()) {
    const name = index ? 'Bravo' : 'Alpha';
    const check = (ok: boolean, what: string) => { if (!ok) failures.push(`${name}: ${what}`); };
    const bounds = pane.getBoundingClientRect();
    const scroll = pane.querySelector<HTMLElement>('.ade-transcript-scroll')!;
    const reply = pane.querySelector<HTMLElement>('.ade-assistant-prose strong')!;
    const composer = pane.querySelector('.ade-composer-frame')!.getBoundingClientRect();
    const input = pane.querySelector('textarea')!;
    const send = checkChatStyles(pane, input, params.get('scale'), check);
    const end = reply.getBoundingClientRect();
    check(reply.textContent === `${name} 完成`, 'wrong reply');
    check(input.placeholder === (params.has('zh') ? '回复' : 'Reply'), 'incorrect locale');
    const controls = pane.querySelector('.ade-composer-controls')!.getBoundingClientRect();
    check(input.rows === 1 && composer.height === 46, 'unexpected reply geometry');
    check(controls.top >= composer.bottom && controls.right <= bounds.right, 'picker overlaps input');
    check(scroll.scrollHeight > scroll.clientHeight, 'fixture should be scrollable');
    check(scroll.scrollWidth <= scroll.clientWidth + 1, 'code or table overflows chat');
    check(Math.abs(scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight) < 2, 'not pinned to latest');
    check(end.height > 0 && end.top >= scroll.getBoundingClientRect().top && end.bottom <= composer.top, 'reply clipped');
    check(composer.bottom <= innerHeight && composer.width > 0 && send.width > 0 &&
      send.left >= bounds.left && send.right <= bounds.right && send.bottom <= composer.bottom, 'composer clipped');
    check(Boolean(pane.querySelector('.ade-md-table') && pane.querySelector('.ade-code-pre')), 'missing table/code block');
    const hit = document.elementFromPoint(end.x + end.width / 2, end.y + end.height / 2);
    check(Boolean(hit && reply.contains(hit)), 'last line covered by another layer');
    if (index) check(panes[index - 1]!.getBoundingClientRect().right <= bounds.left + 1, 'panes overlap');
  }
  return failures;
}

function checkTheme(params: URLSearchParams, failures: string[]) {
  const theme = getComputedStyle(document.querySelector('.ade-shell')!);
  if (theme.fontFamily.includes('Geist')) failures.push('Expected platform typography');
  const canvas = params.has('dark') ? 'rgb(22, 22, 22)' : 'rgb(250, 250, 250)';
  if (theme.backgroundColor !== canvas) failures.push('Unexpected neutral canvas ' + theme.backgroundColor);
  const red = (color: string) => Number(color.match(/\d+/)?.[0]);
  const contrast = red(theme.color) - red(theme.backgroundColor);
  if ((params.has('dark') ? contrast : -contrast) < 100) failures.push('Theme foreground/background reversed or too faint');
}

function checkChatStyles(pane: HTMLElement, input: HTMLTextAreaElement, scale: string | null,
  check: (ok: boolean, what: string) => void) {
  const { bodySize, composerSize } = chatSizes(scale);
  const primary = pane.querySelector<HTMLButtonElement>('.ade-composer-primary-btn')!;
  const send = primary.getBoundingClientRect();
  const idle = getComputedStyle(primary);
  check(primary.disabled && idle.backgroundColor === 'rgba(0, 0, 0, 0)' &&
    idle.borderWidth === '0px' && idle.boxShadow === 'none' && idle.outlineStyle === 'none', 'idle arrow has a filled or outlined button');
  check(send.width === 28 && send.height === 28, 'wrong primary button size');
  const prose = getComputedStyle(pane.querySelector('.ade-assistant-prose')!);
  check(prose.fontSize === bodySize + 'px' && Math.abs(parseFloat(prose.lineHeight) - bodySize * 1.72) < 0.01,
    'wrong reading scale');
  check(getComputedStyle(input).fontSize === composerSize + 'px', 'wrong composer scale');
  return send;
}

function chatSizes(scale: string | null) {
  if (scale === 'small') return { bodySize: 13, composerSize: 12 };
  if (scale === 'large') return { bodySize: 16, composerSize: 15 };
  return { bodySize: 14, composerSize: 13 };
}
