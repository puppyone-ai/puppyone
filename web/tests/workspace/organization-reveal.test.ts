import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import light from '../../../fixtures/workspace/organization-light.json';
import { hues, markHue, moment, picture, pictures, texels } from '@/features/workspace/organizationLight';
import { revealOrganization } from '@/features/workspace/organizationReveal';

it('moves and is painted like the Desktop light', () => {
  for (const { t, ...wanted } of light.moments) {
    const at = moment(t);
    expect(at.front).toBeCloseTo(wanted.front, 0);
    at.lights.forEach((opacity, i) => expect(opacity).toBeCloseTo(wanted.lights[i]!, 2));
  }
  for (const mark of light.lights) {
    const colors = hues(mark, mark.dark);
    colors.flat().forEach((value, i) => expect(value).toBeCloseTo(mark.colors.flat()[i]!, 2));
    const painted = new Map(pictures.map(t => [t, picture(colors, mark.dark, t)]));
    for (const { t, row, column, rgba } of mark.texels) {
      const pixels = painted.get(t as 0.12)!;
      rgba.forEach((wanted, i) => {
        expect(Math.abs(pixels[(row * texels.width + column) * 4 + i]! - wanted)).toBeLessThanOrEqual(1);
      });
    }
  }
});

it('takes its colour from the workspace mark', () => {
  expect(markHue('#5B86B8').hue).toBeCloseTo(253, 0);
  expect(markHue('#5B86B8').chroma).toBe(1);
  // A slate mark has little colour of its own.
  expect(markHue('#6A7F8F').chroma).toBeLessThan(0.5);
});

type Playing = { onfinish?: () => void; part: string };
let calm = false;
let playing: Playing[] = [];
let started: { update: () => void; ready: () => Promise<void>; skip: ReturnType<typeof vi.fn> }[] = [];

beforeEach(() => {
  calm = false;
  playing = [];
  started = [];
  vi.stubGlobal('matchMedia', () => ({ matches: calm }));
  HTMLCanvasElement.prototype.getContext = vi.fn(() => ({
    createImageData: (width: number, height: number) => ({ data: new Uint8ClampedArray(width * height * 4) }),
    putImageData: vi.fn(),
  })) as never;
  document.documentElement.animate = vi.fn((_, options: KeyframeAnimationOptions) => {
    const animation: Playing = { part: options.pseudoElement! };
    playing.push(animation);
    return animation as unknown as Animation;
  });
  document.startViewTransition = vi.fn((update: () => void) => {
    let resolve!: () => void;
    const ready = new Promise<void>(done => { resolve = done; });
    const skip = vi.fn();
    started.push({ update, ready: async () => { resolve(); await ready; await ready; }, skip });
    return { ready, finished: new Promise(() => {}), skipTransition: skip };
  }) as never;
});
afterEach(() => {
  vi.unstubAllGlobals();
  Reflect.deleteProperty(document, 'startViewTransition');
  Reflect.deleteProperty(document.documentElement, 'animate');
});

const lights = () => document.querySelectorAll('canvas').length;

it('puts the new workspace on screen under the light and leaves nothing behind', async () => {
  const update = vi.fn(() => true);
  revealOrganization('#5B86B8', true, update);
  const [transition] = started;
  // The old workspace is caught as it was, without the light on it.
  expect(update).not.toHaveBeenCalled();
  expect(lights()).toBe(0);
  transition!.update();
  expect(update).toHaveBeenCalledOnce();
  expect(lights()).toBe(2);
  await transition!.ready();
  expect(playing.map(({ part }) => part)).toEqual([
    '::view-transition-new(root)',
    '::view-transition-group(organization-light-0)',
    '::view-transition-group(organization-light-1)',
  ]);
  playing.find(({ onfinish }) => onfinish)!.onfinish!();
  expect(lights()).toBe(0);
  expect(transition!.skip).toHaveBeenCalledOnce();
});

it('a second switch replaces the light of the first', async () => {
  const [first, second] = [vi.fn(() => true), vi.fn(() => true)];
  revealOrganization('#5B86B8', true, first);
  revealOrganization('#C9765C', true, second);
  // The browser still runs the update of a transition it skipped.
  started.forEach(({ update }) => update());
  expect(first).toHaveBeenCalledOnce();
  expect(second).toHaveBeenCalledOnce();
  expect(started[0]!.skip).toHaveBeenCalled();
  expect(lights()).toBe(2);
  await started[1]!.ready();
  playing.find(({ onfinish }) => onfinish)!.onfinish!();
  expect(lights()).toBe(0);
});

it('shows no light when the workspace stayed', async () => {
  revealOrganization('#5B86B8', true, () => false);
  started[0]!.update();
  await started[0]!.ready();
  expect(lights()).toBe(0);
  expect(playing).toEqual([]);
  expect(started[0]!.skip).toHaveBeenCalled();
});

it('switches at once when motion is reduced or the browser cannot do it', () => {
  const update = vi.fn(() => true);
  calm = true;
  revealOrganization('#5B86B8', true, update);
  expect(update).toHaveBeenCalledTimes(1);
  calm = false;
  Reflect.deleteProperty(document, 'startViewTransition');
  revealOrganization('#5B86B8', true, update);
  expect(update).toHaveBeenCalledTimes(2);
  expect(started).toEqual([]);
});
