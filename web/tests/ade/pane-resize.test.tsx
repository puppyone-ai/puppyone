import React, { useSyncExternalStore } from 'react';
import { act, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CollapsiblePaneFrame } from '@/features/ade/motion/motionPrimitives';
import { useAdePanes } from '@/features/ade/motion/useAdePanes';
import { AdeLibraryStore } from '@/features/ade/store/libraryStore';

function Harness({ library, right = false }: { library: AdeLibraryStore; right?: boolean }) {
  const state = useSyncExternalStore(library.subscribe, library.getSnapshot);
  const panes = useAdePanes(library, state, true);
  const pane = right ? panes.drawer : panes.sidebar;
  return (
    <CollapsiblePaneFrame
      side={right ? 'right' : 'left'}
      open={pane.open}
      width={pane.width}
      resizing={pane.tracking}
      keepResizeHandle={pane.dragging}
      data-testid="sidebar"
      resizeHandle={<div data-testid="gutter" onPointerDown={pane.onPointerDown} />}
    >
      <input data-testid="field" />
    </CollapsiblePaneFrame>
  );
}

function pointer(type: string, clientX: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX, clientY: 300, button: 0 });
  Object.defineProperty(event, 'pointerId', { value: 1 });
  return event;
}

function drag(gutter: HTMLElement, from: number, to: number) {
  fireEvent(gutter, pointer('pointerdown', from));
  act(() => {
    window.dispatchEvent(pointer('pointermove', to));
    window.dispatchEvent(pointer('pointerup', to));
  });
}

describe('ADE pane resize', () => {
  beforeEach(() => {
    window.localStorage.clear();
    vi.stubGlobal('requestAnimationFrame', () => 1);
    vi.stubGlobal('cancelAnimationFrame', () => {});
  });
  afterEach(() => vi.unstubAllGlobals());

  it('keeps a right drawer drag active when an input in the page blurs', () => {
    const library = new AdeLibraryStore('drawer-test');
    library.setDrawerOpen(true);
    library.setDrawerWidth(350);
    vi.stubGlobal('innerWidth', 1440);
    const view = render(<Harness library={library} right />);
    const field = view.getByTestId('field');
    field.focus();
    let frame: FrameRequestCallback | undefined;
    vi.stubGlobal('requestAnimationFrame', (fn: FrameRequestCallback) => { frame = fn; return 1; });
    fireEvent(view.getByTestId('gutter'), pointer('pointerdown', 1090));
    act(() => {
      window.dispatchEvent(pointer('pointermove', 940));
      frame?.(0);
    });
    const width = () => view.getByTestId('sidebar').style.getPropertyValue('--ade-pane-frame-width');
    expect(width()).toBe('500px');
    act(() => field.blur());
    act(() => { window.dispatchEvent(pointer('pointerup', 920)); });
    expect(width()).toBe('520px');
    expect(library.getSnapshot().drawer.width).toBe(520);
    expect(new AdeLibraryStore('drawer-test').getSnapshot().drawer.width).toBe(520);
  });

  it('still cancels the right drawer drag on actual window blur and Escape', () => {
    const library = new AdeLibraryStore('drawer-cancel');
    library.setDrawerOpen(true);
    library.setDrawerWidth(350);
    const view = render(<Harness library={library} right />);
    for (const cancel of [new Event('blur'), new KeyboardEvent('keydown', { key: 'Escape' })]) {
      fireEvent(view.getByTestId('gutter'), pointer('pointerdown', 674));
      act(() => {
        window.dispatchEvent(pointer('pointermove', 620));
        window.dispatchEvent(cancel);
        window.dispatchEvent(pointer('pointerup', 600));
      });
      expect(library.getSnapshot().drawer.width).toBe(350);
      expect(document.body.classList.contains('ade-pane-resizing')).toBe(false);
    }
  });

  it('reopens at the stored width after a drag collapsed the sidebar', () => {
    const library = new AdeLibraryStore('pane-test');
    library.setSidebarWidth(320);
    const view = render(<Harness library={library} />);
    const frame = view.getByTestId('sidebar');

    drag(view.getByTestId('gutter'), 320, 10);
    expect(library.getSnapshot().sidebarCollapsed).toBe(true);
    // Desktop's commit: a drag collapse stores the minimum as the width Show reopens at.
    expect(library.getSnapshot().sidebarWidth).toBe(220);

    act(() => library.setSidebarCollapsed(false));
    expect(frame.style.getPropertyValue('--ade-pane-frame-width')).toBe('220px');
    expect(frame.style.getPropertyValue('--ade-pane-content-width')).toBe('220px');
  });

  it('a plain drag commits one width and the frame follows it', () => {
    const library = new AdeLibraryStore('pane-test');
    library.setSidebarWidth(260);
    const view = render(<Harness library={library} />);

    drag(view.getByTestId('gutter'), 260, 340);
    expect(library.getSnapshot().sidebarWidth).toBe(340);
    expect(library.getSnapshot().sidebarCollapsed).toBe(false);
    const frame = view.getByTestId('sidebar');
    expect(frame.style.getPropertyValue('--ade-pane-frame-width')).toBe('340px');
    expect(document.body.classList.contains('ade-pane-resizing')).toBe(false);
  });
});
