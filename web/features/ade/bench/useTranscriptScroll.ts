import { type MouseEvent, useCallback, useEffect, useRef, useState } from 'react';
import type { AgentRun } from '@/client/application/agent/types';

/** Per-pane stickiness. A layout change isn't an explicit request to leave the live edge. */
export function useTranscriptScroll(tail: AgentRun | undefined) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const inspecting = useRef(false);
  const jumpTarget = useRef<number>();
  const previousTail = useRef(tail);
  const viewport = useRef<{ width: number; height: number } | null>(null);
  const [atBottom, setAtBottom] = useState(true);
  const [unreadWhileScrolled, setUnreadWhileScrolled] = useState(false);
  const [fadeOpacity, setFadeOpacity] = useState(0);

  const scrollToBottom = useCallback((smooth = false) => {
    const el = scrollRef.current;
    if (!el) return;
    inspecting.current = false;
    const end = el.scrollHeight;
    jumpTarget.current = smooth ? end - el.clientHeight : undefined;
    el.scrollTo({ top: end, behavior: smooth ? 'smooth' : 'auto' });
    setUnreadWhileScrolled(false);
  }, []);

  useEffect(() => {
    const previous = previousTail.current;
    previousTail.current = tail;
    // Let ResizeObserver pin actual height changes. Reading scrollHeight on
    // each token would force layout even when it still fits on the same line.
    if (atBottom) {
      if (tail?.id !== previous?.id || typeof ResizeObserver === 'undefined') scrollToBottom();
    } else if (tail && (tail.id !== previous?.id || tail.snapshot.text !== previous.snapshot.text)) {
      setUnreadWhileScrolled(true);
    }
  }, [atBottom, scrollToBottom, tail]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      viewport.current = { width: el.clientWidth, height: el.clientHeight };
      // Opening a disclosure is an explicit request to read at this position.
      // Pinning the bottom on every animation frame would move the clicked
      // summary off screen. Rejoin the live edge if the user folds it back.
      if (inspecting.current) {
        const distance = el.scrollHeight - el.scrollTop - el.clientHeight;
        if (distance > 24) setAtBottom(false);
        else if (!atBottom) {
          inspecting.current = false;
          setAtBottom(true);
        }
      } else if (atBottom) scrollToBottom();
    });
    observer.observe(el);
    if (el.firstElementChild) observer.observe(el.firstElementChild);
    return () => observer.disconnect();
  }, [atBottom, scrollToBottom]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const cancel = () => { jumpTarget.current = undefined; };
    const input = ['wheel', 'pointerdown', 'touchstart', 'keydown', 'scrollend'];
    for (const event of input) el.addEventListener(event, cancel, { passive: true });
    return () => { for (const event of input) el.removeEventListener(event, cancel); };
  }, []);

  const handleDisclosure = (event: MouseEvent<HTMLDivElement>) => {
    if (atBottom && event.target instanceof Element && event.target.closest('.ade-tool-group button[aria-expanded="false"]')) {
      inspecting.current = true;
    }
  };

  const handleScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    // Browser scroll anchoring can fire before ResizeObserver on a viewport change.
    const size = viewport.current;
    if (atBottom && size && (size.width !== el.clientWidth || size.height !== el.clientHeight)) {
      scrollToBottom();
      return;
    }
    const distance = el.scrollHeight - el.scrollTop - el.clientHeight;
    // A smooth jump may arrive at the previous end after more lines have
    // appeared. Reattach when it gets there unless the reader interrupted it.
    const arrived = jumpTarget.current !== undefined && el.scrollTop >= jumpTarget.current - 1;
    const pinned = arrived || distance < (atBottom ? 96 : 24);
    if (arrived) scrollToBottom();
    if (pinned) { inspecting.current = false; setUnreadWhileScrolled(false); }
    setAtBottom(pinned);
    setFadeOpacity(Math.min(1, Math.max(0, el.scrollTop / 24)));
  };
  return { scrollRef, handleScroll, handleDisclosure, scrollToBottom, atBottom, unreadWhileScrolled, fadeOpacity };
}
