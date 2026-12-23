import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent } from '@testing-library/react';
import { bindScreenControl } from '@/features/ade/personal/screenControl';

function setup() {
  const video = document.createElement('video');
  video.tabIndex = -1;
  document.body.appendChild(video);
  Object.defineProperties(video, { videoWidth: { value: 1920 }, videoHeight: { value: 1080 } });
  video.getBoundingClientRect = () => new DOMRect(10, 20, 480, 400);
  video.setPointerCapture = vi.fn();
  const channel = { readyState: 'open', send: vi.fn() };
  const events = () => channel.send.mock.calls.map(([text]) => JSON.parse(text));
  const changed = vi.fn();
  const failed = vi.fn();
  const controls = bindScreenControl(video, channel as unknown as RTCDataChannel, changed, failed);
  const pointer = (type: string, button: number, x = 250, y = 220) => {
    const event = new MouseEvent('pointer' + type, { button, clientX: x, clientY: y, cancelable: true });
    Object.defineProperties(event, { isPrimary: { value: true }, pointerId: { value: 1 } });
    video.dispatchEvent(event);
  };
  return { video, channel, events, changed, failed, controls, pointer };
}

const enable = { t: 'control', enabled: true };
const disable = { t: 'control', enabled: false };
const center = { t: 'p', x: 960, y: 540 };

describe('personal screen input', () => {
  afterEach(() => {
    window.dispatchEvent(new Event('blur'));
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it('ignores bars and unowned events, consumes the first click and maps the next drag', () => {
    const { video, events, controls, pointer } = setup();
    pointer('down', 0, 250, 30);
    fireEvent.keyDown(video, { key: 'x' });
    fireEvent.click(video, { clientX: 250, clientY: 30 });
    expect(events()).toEqual([]);
    pointer('down', 0);
    pointer('up', 0);
    fireEvent.click(video, { clientX: 250, clientY: 220 });
    expect(document.activeElement).toBe(video);
    expect(events()).toEqual([enable]);
    pointer('down', 0, 40, 21);
    pointer('down', 0);
    pointer('move', 0, 130, 220);
    pointer('up', 0, 700, 100);
    expect(events().slice(1)).toEqual([{ ...center, m: 1 }, { ...center, x: 480, m: 0 }]);
    controls.dispose();
    controls.take();
    expect(events().at(-1)).toEqual(disable);
  });

  it('sends right and middle clicks and accumulates two-axis wheel steps without scrolling the page', () => {
    const { video, events, controls, pointer } = setup();
    controls.take();
    for (const button of [2, 1]) {
      pointer('down', button);
      pointer('up', button);
    }
    expect(fireEvent.contextMenu(video)).toBe(false);
    const point = { clientX: 250, clientY: 220 };
    expect(fireEvent.wheel(video, { ...point, deltaY: -12 })).toBe(false);
    fireEvent.wheel(video, { ...point, deltaY: -12, deltaX: 24 });
    expect(events().slice(1)).toEqual([4, 0, 2, 0, 8, 0, 64, 0].map(m => ({ ...center, m })));
    controls.dispose();
  });

  it.each(['Escape', 'blur', 'pagehide', 'pointercancel', 'dispose'])('releases input before %s', reason => {
    const { video, events, controls, pointer } = setup();
    controls.take();
    pointer('down', 0);
    fireEvent.keyDown(video, { key: 'a', code: 'KeyA', ctrlKey: true });
    if (reason === 'Escape') fireEvent.keyDown(video, { key: 'Escape' });
    else if (reason === 'dispose') controls.dispose();
    else if (reason === 'pointercancel') video.dispatchEvent(new Event(reason));
    else window.dispatchEvent(new Event(reason));
    pointer('up', 0);
    fireEvent.click(video, { clientX: 250, clientY: 220 });
    fireEvent.keyUp(video, { key: 'a' });
    controls.dispose();
    expect(events()).toEqual([enable, { ...center, m: 1 },
      { t: 'k', d: true, s: 0xffe3 }, { t: 'k', d: true, s: 97 },
      { t: 'k', d: false, s: 97 }, { t: 'k', d: false, s: 0xffe3 },
      { ...center, m: 0 }, disable]);
  });

  it('never keeps an input session after a channel failure', () => {
    const { channel, events, controls, changed, failed } = setup();
    channel.send.mockImplementation(() => { throw new Error('closed'); });
    controls.take();
    controls.take();
    expect(events()).toEqual([enable]);
    expect(changed).not.toHaveBeenCalled();
    expect(failed).toHaveBeenCalledOnce();
    controls.dispose();
  });
});
