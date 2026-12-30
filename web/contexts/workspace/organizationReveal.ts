// Same wave, timing and ember trajectories as Desktop's organization_transition.
// Paint over the destination only. No screenshots, retained panes or input lock.
const duration = 780;

function edge(x: number, height: number, t: number) {
  const travel = t + 0.2 * t * (1 - t);
  const phase = t * 9;
  const noise = Math.sin(x * 0.021 - phase * 0.56) + 0.65 * Math.sin(x * 0.047 + phase);
  const heat = Math.max(0, 0.56 * Math.sin(x * 0.093 + noise + phase)
    + 0.44 * Math.sin(x * 0.167 - phase * 1.6));
  return height + 78 - (height + 156) * travel
    + 17 * Math.sin(x * 0.008 + phase * 0.37 + 0.28 * noise)
    + 8 * noise + 3 * Math.sin(x * 0.074 + noise)
    + 1.6 * Math.sin(x * 0.49 - phase * 2) - 19 * heat ** 3;
}

const bloom = [
  [11, '#ff6322', 0.28, 40], [5, '#ff7323', 0.76, 16],
  [3, '#ffae47', 0.87, 8], [1.35, '#fff6d3', 1, 0],
] as const;

function paint(ctx: CanvasRenderingContext2D, w: number, h: number, t: number, paper: string) {
  const front = new Path2D();
  const steps = Math.min(720, Math.ceil(w / 3));
  front.moveTo(0, edge(0, h, t));
  for (let i = 1; i <= steps; i++) {
    const x = w * i / steps;
    front.lineTo(x, edge(x, h, t));
  }
  const sheet = new Path2D(front);
  sheet.lineTo(w, -128);
  sheet.lineTo(0, -128);
  sheet.closePath();
  ctx.clearRect(0, 0, w, h);
  ctx.fillStyle = paper;
  ctx.globalAlpha = 0.94 - 0.26 * t;
  ctx.fill(sheet);
  const fade = Math.min(1, (1 - t) * 7);
  ctx.lineJoin = 'round';
  ctx.shadowColor = '#ff6515';
  for (const [width, color, opacity, blur] of bloom) {
    ctx.shadowBlur = blur * ctx.getTransform().a;
    ctx.lineWidth = width;
    ctx.strokeStyle = color;
    ctx.globalAlpha = opacity * fade;
    ctx.stroke(front);
  }
  ctx.shadowColor = 'transparent';
  const count = Math.min(140, Math.max(12, Math.floor(w / 14)));
  for (let i = 0; i < count; i++) {
    const age = (i * 0.75488 + t * 2.4) % 1;
    const x = (i * 0.618034 % 1) * w + Math.sin(i + t * 8) * 9;
    const y = edge(x, h, t) - age * (28 + (i * 0.371 % 1) * 58);
    const r = 0.7 + (i * 0.421 % 1) * 1.4;
    ctx.fillStyle = i % 3 === 0 ? '#ffedb3' : '#ff912f';
    ctx.globalAlpha = (1 - age) * fade;
    ctx.fillRect(x, y, r, r * 1.65);
  }
}

export function revealOrganization() {
  const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)');
  if (reduced?.matches || typeof Path2D === 'undefined') return;
  const canvas = document.createElement('canvas');
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  canvas.setAttribute('aria-hidden', 'true');
  canvas.style.cssText = 'pointer-events:none;position:fixed;inset:0;width:100%;height:100%;z-index:2147483647;background:var(--po-canvas)';
  document.body.append(canvas);
  const paper = getComputedStyle(canvas).backgroundColor;
  canvas.style.background = 'transparent';
  const start = performance.now();
  let frame = 0;
  function stop() {
    cancelAnimationFrame(frame);
    canvas.remove();
  }
  const draw = (now: number) => {
    const t = Math.max(0, (now - start) / duration);
    if (t >= 1 || reduced?.matches) return stop();
    const { innerWidth: w, innerHeight: h } = window;
    const scale = Math.min(window.devicePixelRatio || 1, 2);
    const width = Math.ceil(w * scale);
    const height = Math.ceil(h * scale);
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    ctx.setTransform(scale, 0, 0, scale, 0, 0);
    paint(ctx, w, h, t, paper);
    frame = requestAnimationFrame(draw);
  };
  draw(start);
  return stop;
}
