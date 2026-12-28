import { createRef } from 'react';
import { fireEvent, render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SidebarScroll } from '@/features/ade/sidebar/SidebarScroll';

afterEach(() => vi.unstubAllGlobals());

function renderList(underControls = true) {
  let resize = () => {};
  const disconnect = vi.fn();
  const observe = vi.fn();
  vi.stubGlobal('ResizeObserver', class {
    constructor(callback: () => void) { resize = callback; }
    observe = observe;
    disconnect = disconnect;
  });

  const scrollRef = createRef<HTMLDivElement>();
  const view = render(<SidebarScroll scrollRef={scrollRef} sessions underControls={underControls}>
    <span>Chats</span>
  </SidebarScroll>);
  const list = scrollRef.current!;
  function size(height: number, contentHeight: number) {
    Object.defineProperties(list, {
      clientHeight: { configurable: true, value: height },
      scrollHeight: { configurable: true, value: contentHeight },
    });
    resize();
  }
  function scroll(top: number) {
    list.scrollTop = top;
    fireEvent.scroll(list);
  }
  const fades = () => ['top', 'bottom'].map(edge => list.style.getPropertyValue('--ade-fade-' + edge));
  return { size, scroll, fades, observe, disconnect, list, unmount: view.unmount };
}

describe('Sidebar scroll edges', () => {
  it('follows the Rust 8/10px overlap and tapers over at most 12px on the overflowing side', () => {
    const { size, scroll, fades } = renderList();
    size(200, 400);
    expect(fades()).toEqual(['0px', '22px']);
    scroll(3);
    expect(fades()).toEqual(['11px', '22px']);
    scroll(100);
    expect(fades()).toEqual(['20px', '22px']);
    scroll(198);
    expect(fades()).toEqual(['20px', '12px']);
    scroll(210);
    expect(fades()).toEqual(['20px', '0px']);
    scroll(-10);
    expect(fades()).toEqual(['0px', '22px']);
  });

  it('tracks folding and resizing without a scroll event and clears both edges for short lists', () => {
    const { size, scroll, fades, observe, list, unmount, disconnect } = renderList();
    expect(observe).toHaveBeenCalledWith(list);
    expect(observe).toHaveBeenCalledWith(list.firstElementChild);
    size(32, 300);
    scroll(80);
    expect(fades()).toEqual(['15px', '17px']);
    size(300, 300);
    expect(fades()).toEqual(['0px', '0px']);
    unmount();
    expect(disconnect).toHaveBeenCalledOnce();
  });

  it('keeps the fade inside the viewport without fixed computer controls', () => {
    const { size, scroll, fades } = renderList(false);
    size(200, 450);
    scroll(40);
    expect(fades()).toEqual(['12px', '12px']);
  });
});
