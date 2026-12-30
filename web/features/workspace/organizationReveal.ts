import { flushSync } from 'react-dom';
import { arc, area, duration, hues, markHue, moment, picture, pictures, sheet, smooth, texels } from './organizationLight';

// The browser's own cross-fade is off, and the new workspace takes clicks
// while the old one is still leaving.
const styles = `
::view-transition { pointer-events: none }
::view-transition-old(*), ::view-transition-new(*) { animation: none; mix-blend-mode: normal }`;

const steps = Array.from({ length: 49 }, (_, i) => moment(i / 48));
let stop: (() => void) | undefined;

function paint(color: string, dark: boolean) {
  const layer = document.createElement('div');
  layer.setAttribute('aria-hidden', 'true');
  layer.append(Object.assign(document.createElement('style'), { textContent: styles }));
  const colors = hues(markHue(color), dark);
  pictures.forEach((t, i) => {
    const canvas = Object.assign(document.createElement('canvas'), texels);
    canvas.style.cssText = `position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;view-transition-name:organization-light-${i}`;
    const context = canvas.getContext('2d')!;
    const pixels = context.createImageData(texels.width, texels.height);
    pixels.data.set(picture(colors, dark, t));
    context.putImageData(pixels, 0, 0);
    layer.append(canvas);
  });
  return layer;
}

function rise() {
  const across = innerWidth / sheet.width;
  const down = innerHeight / sheet.height;
  const play = (part: string, keyframes: Keyframe[]) => document.documentElement.animate(keyframes, {
    duration, fill: 'both', pseudoElement: `::view-transition-${part}`,
  });
  // The new workspace shows inside the arc.
  const reach = arc.radius + arc.feather;
  const edge = Array.from({ length: 9 }, (_, i) =>
    `rgb(0 0 0 / ${1 - smooth(0, 1, i / 8)}) ${100 * (1 - arc.feather * 2 * (1 - i / 8) / reach)}%`);
  const mask = {
    maskImage: `radial-gradient(${reach * across}px ${reach * down}px at ${arc.apex * across}px ${reach * down}px, ${edge.join()})`,
    maskRepeat: 'no-repeat',
    maskSize: `${innerWidth}px ${2 * innerHeight}px`,
  };
  play('new(root)', steps.map(({ front }) => ({ ...mask, maskPosition: `0 ${(front - arc.feather) * down}px` })));
  // The light is painted small and only ever moves.
  const scale = `scale(${area.width / texels.width * across}, ${area.height / texels.height * down})`;
  return pictures.map((_, i) => play(`group(organization-light-${i})`, steps.map(({ front, lights }) => ({
    transform: `translate(${area.left * across}px, ${(front + area.top) * down}px) ${scale}`,
    transformOrigin: '0 0',
    opacity: lights[i],
  }))))[0]!;
}

/** Puts another workspace on screen with `update` while a light in its colour
 *  rises over the one that was there. `update` returns false when it stayed. */
export function revealOrganization(color: string, dark: boolean, update: () => boolean) {
  stop?.();
  if (!document.startViewTransition || matchMedia('(prefers-reduced-motion: reduce)').matches) {
    update();
    return;
  }
  const light = paint(color, dark);
  let moved = false;
  const transition = document.startViewTransition(() => {
    flushSync(() => { moved = update(); });
    // Another switch may have taken over before this one was on screen.
    if (moved && stop === end) document.body.append(light);
  });
  // The light has to be gone before the page itself is drawn again.
  const end = () => {
    if (stop === end) stop = undefined;
    light.remove();
    transition.skipTransition();
  };
  stop = end;
  transition.ready.then(() => {
    if (moved) rise().onfinish = end;
    else end();
  }, end);
  transition.finished.then(end, end);
}
