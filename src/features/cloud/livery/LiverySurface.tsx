import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  paintLiveryToCanvas,
  resolveLiveryAccent,
  type LiveryFamily,
  type LiveryPaintMeta,
  type LiveryStarMember,
} from "./liveryEngine";
import "./livery.css";

const SIGNAL_TICK_MS = 2500;

/**
 * Full-width livery canvas layer rendered behind an ADE Cloud Header.
 * Observes its own box size and measures the open middle track between left/right
 * decals so the star-chart constellation sits naturally in the uncluttered space.
 */
export function LiveryBanner({
  family,
  seed,
  members,
  activityBuckets,
  previewMode = false,
  animate = true,
  className,
  onMeta,
}: Readonly<{
  family: LiveryFamily;
  seed: number;
  members?: readonly LiveryStarMember[];
  activityBuckets?: readonly number[];
  previewMode?: boolean;
  animate?: boolean;
  className?: string;
  onMeta?: (meta: LiveryPaintMeta) => void;
}>) {
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState<{ width: number; height: number; free: readonly [number, number] | null }>({
    width: 0,
    height: 0,
    free: null,
  });
  const [tick, setTick] = useState(0);
  const [liveStars, setLiveStars] = useState<readonly (readonly [number, number])[]>([]);

  useEffect(() => {
    if (family !== "signal" || !animate) return undefined;
    const timer = window.setInterval(() => setTick((value) => value + 1), SIGNAL_TICK_MS);
    return () => window.clearInterval(timer);
  }, [animate, family]);

  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return undefined;

    const measure = () => {
      const box = host.getBoundingClientRect();
      const width = Math.round(box.width);
      const height = Math.round(box.height);
      if (width <= 0 || height <= 0) return;
      let free: readonly [number, number] | null = null;
      const header = host.parentElement;
      if (header) {
        const leftEl = header.querySelector<HTMLElement>(".desktop-titlebar-left, [data-livery-decal='start']");
        const rightEl = header.querySelector<HTMLElement>(".desktop-titlebar-trailing, [data-livery-decal='end']");
        if (leftEl && rightEl) {
          const leftRect = leftEl.getBoundingClientRect();
          const rightRect = rightEl.getBoundingClientRect();
          const left = Math.max(12, Math.round(leftRect.right - box.left + 16));
          const right = Math.min(width - 12, Math.round(rightRect.left - box.left - 16));
          if (right - left > 48) free = [left, right];
        }
      }
      setSize((prev) => (
        prev.width === width
        && prev.height === height
        && prev.free?.[0] === free?.[0]
        && prev.free?.[1] === free?.[1]
          ? prev
          : { width, height, free }
      ));
    };

    measure();
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(measure) : null;
    observer?.observe(host);
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || size.width <= 0 || size.height <= 0) return;
    const meta = paintLiveryToCanvas(canvas, family, seed, size.width, size.height, {
      members,
      activityBuckets,
      tick,
      freeSpan: size.free,
      previewMode,
    });
    setLiveStars(meta.liveStars ?? []);
    onMeta?.(meta);
  }, [activityBuckets, family, members, onMeta, previewMode, seed, size.free, size.height, size.width, tick]);

  const fadeKey = `${family}:${seed}`;
  return (
    <div
      ref={hostRef}
      className={className ? `po-livery-layer ${className}` : "po-livery-layer"}
      data-livery-family={family}
      data-livery-seed={seed}
      style={{ "--po-livery-accent": resolveLiveryAccent(family, seed) } as React.CSSProperties}
      aria-hidden="true"
    >
      <canvas
        key={animate ? fadeKey : "static"}
        ref={canvasRef}
        className={animate ? "po-livery-canvas po-livery-canvas-fade" : "po-livery-canvas"}
      />
      {liveStars.map(([x, y], idx) => (
        <i
          key={`${idx}:${Math.round(x)}:${Math.round(y)}`}
          className="po-livery-twinkle"
          style={{ left: `${x}px`, top: `${y}px`, animationDelay: `${(x % 7) * 0.17}s` }}
        />
      ))}
    </div>
  );
}

/** Small square swatch (12 / 16 / 22px) used in SpaceMark, Header place button, and menus. */
export function LiverySwatch({
  family,
  seed,
  width,
  height,
  className,
  previewMode = true,
}: Readonly<{
  family: LiveryFamily;
  seed: number;
  width: number;
  height: number;
  className?: string;
  previewMode?: boolean;
}>) {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    paintLiveryToCanvas(canvas, family, seed, width, height, { previewMode });
  }, [family, height, previewMode, seed, width]);

  return (
    <span
      className={className ? `po-livery-swatch ${className}` : "po-livery-swatch"}
      style={{ width, height }}
      data-livery-family={family}
      data-livery-seed={seed}
      aria-hidden="true"
    >
      <canvas ref={canvasRef} className="po-livery-swatch-canvas" />
    </span>
  );
}
