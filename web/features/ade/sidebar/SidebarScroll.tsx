import { useLayoutEffect, useRef, type CSSProperties, type ReactNode, type RefObject } from 'react';

// Match agent_sidebar/edges.rs. The list can slide into the fixed controls'
// padding, but only the part that has actually scrolled away should fade.
const UNDER_HEADER = 8;
const UNDER_ACCOUNT = 10;
const FEATHER = 12;

function setFade(style: CSSStyleDeclaration, edge: string, reach: number) {
  const property = '--ade-fade-' + edge;
  const value = reach + 'px';
  if (style.getPropertyValue(property) !== value) style.setProperty(property, value);
}

export function SidebarScroll({ scrollRef, children, sessions, sections, underControls, onScroll }: {
  scrollRef: RefObject<HTMLDivElement>;
  children: ReactNode;
  sessions?: boolean;
  sections?: boolean;
  underControls?: boolean;
  onScroll?: () => void;
}) {
  const content = useRef<HTMLDivElement>(null);
  const top = underControls ? UNDER_HEADER : 0;
  const bottom = underControls ? UNDER_ACCOUNT : 0;

  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el || !content.current) return;
    const measure = () => {
      const { clientHeight, scrollHeight, scrollTop, style } = el;
      const range = Math.max(0, scrollHeight - clientHeight);
      const y = Math.max(0, Math.min(range, scrollTop));
      const inside = Math.min(FEATHER, Math.max(0, clientHeight - top - bottom) / 2);
      setFade(style, 'top', y > 0 ? top + Math.min(inside, y) : 0);
      setFade(style, 'bottom', range > y ? bottom + Math.min(inside, range - y) : 0);
    };
    measure();
    el.addEventListener('scroll', measure, { passive: true });
    // Groups animate and chats arrive independently of viewport resizes.
    const resize = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(measure) : null;
    resize?.observe(el);
    resize?.observe(content.current);
    return () => {
      el.removeEventListener('scroll', measure);
      resize?.disconnect();
    };
  }, [scrollRef, top, bottom]);

  return <div ref={scrollRef} onScroll={onScroll}
    className={sessions ? 'ade-sidebar-scroll ade-session-list' : 'ade-sidebar-scroll'}
    data-sections={sections || undefined}
    style={{ '--ade-under-header': top + 'px', '--ade-under-account': bottom + 'px' } as CSSProperties}>
    <div className="ade-sidebar-scroll-content" ref={content}>{children}</div>
  </div>;
}
