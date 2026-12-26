'use client';

import { useLayoutEffect, useRef, type ReactNode } from 'react';
import { fadeAppends } from './streamFade';

// Match ParagraphUnfold in client/.../chat_session/domain/stream_presentation.rs.
// Only the outer clip animates. Markdown, selection and intrinsic line wrapping
// stay intact. The existing scroll observer follows the changing visible height.
function unfold(box: HTMLElement, content: HTMLElement) {
  let shown = 0, target = 0, velocity = 0, width = 0;
  let previous = 0, frame = 0, ended = 0;
  const stopFade = fadeAppends(content);
  function settle(dispose = false) {
    cancelAnimationFrame(frame);
    frame = velocity = 0;
    shown = target;
    // Keep the last measured boundary until the next size notification. A
    // new line must not first expand the transcript and then shrink it inside
    // ResizeObserver. That feeds a second layout back into the scroll observer.
    if (dispose || ended || document.hidden) box.style.removeProperty('max-height');
    else box.style.maxHeight = target + 'px';
    box.style.removeProperty('height');
    box.style.removeProperty('overflow');
    box.style.removeProperty('mask-image');
  }
  function clip() {
    box.style.removeProperty('max-height');
    box.style.height = shown + 'px';
    box.style.overflow = 'clip';
    const edge = Math.max(0, 1 - (target - shown) / 18);
    box.style.maskImage = `linear-gradient(black max(0px, 100% - 18px), rgba(0,0,0,${edge}))`;
  }
  function tick(now: number) {
    const gap = target - shown;
    if (gap <= 0.5 || (ended && now - ended >= 360) || document.hidden) return settle();
    const dt = Math.min(.05, Math.max(.001, (now - previous) / 1000));
    previous = now;
    const omega = ended ? 19 : 14.5;
    const decay = Math.exp(-omega * dt);
    const a = velocity - omega * gap;
    const step = gap + (a * dt - gap) * decay;
    velocity = (velocity - a * omega * dt) * decay;
    const speed = 460 + 2.4 * gap;
    if (ended) shown += Math.max(step, gap * .7 * dt / Math.max(dt, (360 - now + ended) / 1000));
    else {
      shown += Math.min(step, speed * dt);
      velocity = Math.min(velocity, speed);
    }
    clip();
    frame = requestAnimationFrame(tick);
  }
  const observer = new ResizeObserver(([entry]) => {
    const size = entry.borderBoxSize?.[0];
    const nextWidth = size?.inlineSize ?? content.offsetWidth;
    target = size?.blockSize ?? content.offsetHeight;
    const resized = !width || Math.abs(nextWidth - width) > .5;
    width = nextWidth;
    if (resized || target <= shown + .5 || document.hidden) return settle();
    if (!frame) {
      previous = performance.now();
      clip();
      frame = requestAnimationFrame(tick);
    }
  });
  observer.observe(content);
  return {
    resume() { ended = 0; },
    end() { ended = performance.now(); },
    dispose() { observer.disconnect(); stopFade(); settle(true); },
  };
}

export function StreamingProse({ streaming, children }: { streaming: boolean; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const prose = useRef<HTMLDivElement>(null);
  const reveal = useRef<ReturnType<typeof unfold>>();
  useLayoutEffect(() => {
    if (!box.current || !prose.current || typeof ResizeObserver === 'undefined' ||
      window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
    if (streaming) {
      reveal.current ??= unfold(box.current, prose.current);
      reveal.current.resume();
    } else if (reveal.current) {
      reveal.current.end();
      const deadline = setTimeout(() => {
        reveal.current?.dispose();
        reveal.current = undefined;
      }, 360);
      return () => clearTimeout(deadline);
    }
  }, [streaming]);
  useLayoutEffect(() => () => {
    reveal.current?.dispose();
    reveal.current = undefined;
  }, []);
  return <div ref={box}><div ref={prose} className="ade-assistant-prose">{children}</div></div>;
}
