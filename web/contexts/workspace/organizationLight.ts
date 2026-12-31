// The light that carries one workspace out and the next one in: a wide, soft
// arc that rises from the lower left corner to the top of the window. Desktop
// draws the same light (desktop/app/src/app/organization_transition/light.rs);
// fixtures/workspace/organization-light.json holds both to the same numbers.
export type Color = readonly [number, number, number];

export const duration = 760;
/** The sheet the light is laid out on, stretched over the window. */
export const sheet = { width: 1180, height: 760 };
/** A circle whose highest point is right above the workspace menu. The new
 *  workspace shows inside it, over an edge `feather` wide to both sides. */
export const arc = { apex: 118, radius: 2400, feather: 34 };
/** What a picture of the light covers, with the arc's highest point at zero. */
export const area = { left: -24, top: -384, width: 1230, height: 1290 };
const texel = 6;
export const texels = { width: area.width / texel, height: area.height / texel };
/** The two points of the way whose light is painted. One gives way to the
 *  other, so the bright place travels along the arc. */
export const pictures = [0.12, 0.5] as const;

export function smooth(from: number, to: number, value: number) {
  const x = Math.min(1, Math.max(0, (value - from) / (to - from)));
  return x * x * (3 - 2 * x);
}

function eased(t: number) {
  const curve = (a: number, b: number, u: number) => 3 * (1 - u) * u * ((1 - u) * a + u * b) + u ** 3;
  let [low, high] = [0, 1];
  for (let i = 0; i < 24; i++) {
    const u = (low + high) / 2;
    if (curve(0.36, 0.22, u) < t) low = u;
    else high = u;
  }
  return curve(0.06, 1, (low + high) / 2);
}

/** Where the arc's highest point is, and the opacity of each of the two
 *  pictures, the second over the first. */
export function moment(t: number) {
  const glow = smooth(0, 0.1, t) * (1 - smooth(0.52, 1, t));
  const travel = smooth(pictures[0], pictures[1], t);
  return {
    front: 810 - 1180 * eased(t),
    // Two half-transparent pictures cover less than one whole one, so the
    // first goes later than the second comes: no dip in between.
    lights: [(1 - travel) / (1 - 0.8 * travel), travel].map(share => glow * share),
  };
}

function oklch(l: number, c: number, h: number): Color {
  const a = c * Math.cos(h * Math.PI / 180);
  const b = c * Math.sin(h * Math.PI / 180);
  const L = (l + 0.39633778 * a + 0.21580376 * b) ** 3;
  const M = (l - 0.105561346 * a - 0.06385417 * b) ** 3;
  const S = (l - 0.08948418 * a - 1.2914855 * b) ** 3;
  const encode = (value: number) => {
    const x = Math.min(1, Math.max(0, value));
    return x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055;
  };
  return [
    encode(4.0767417 * L - 3.3077116 * M + 0.23096994 * S),
    encode(-1.268438 * L + 2.6097574 * M - 0.34131938 * S),
    encode(-0.0041960863 * L - 0.7034186 * M + 1.7076147 * S),
  ];
}

/** The hue of a workspace mark, and how much colour it carries: a slate one
 *  gets a quiet light. */
export function markHue(hex: string) {
  const [r, g, b] = [1, 3, 5].map(at => {
    const x = parseInt(hex.slice(at, at + 2), 16) / 255;
    return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
  }) as unknown as Color;
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const x = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const y = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return { hue: (Math.atan2(y, x) * 180 / Math.PI + 360) % 360, chroma: Math.min(1, Math.hypot(x, y) / 0.08) };
}

/** A hue between its two neighbours, left to right. The right one always leans
 *  towards the sky, so no workspace ends in fire. */
export function hues({ hue, chroma }: { hue: number; chroma: number }, dark: boolean) {
  const toSky = (230 - hue + 360) % 360 < 180 ? 1 : -1;
  return [-22, 0, 50].map(turn => oklch(dark ? 0.76 : 0.71, 0.15 * chroma, hue + toSky * turn));
}

function blend(a: Color, b: Color, share: number): Color {
  return [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share, a[2] + (b[2] - a[2]) * share];
}

const white: Color = [1, 1, 1];

/** The light at one of `pictures`, as straight RGBA: a long tail, a wide glow
 *  and a soft bright edge behind the arc, one over the other. */
export function picture([left, own, right]: Color[], dark: boolean, t: number) {
  const pixels = new Uint8ClampedArray(texels.width * texels.height * 4);
  const bottom = area.top + area.height;
  for (let column = 0; column < texels.width; column++) {
    const x = area.left + (column + 0.5) * texel;
    const along = x - arc.apex;
    // One bright place along the arc, and a slow unevenness.
    const strength = 0.4 + 0.62 * Math.exp(-(((along - 40 - 780 * t) / 430) ** 2))
      + 0.07 * (1 + Math.sin(along / 95 + t * 5));
    const place = along / 1062 + 0.06 - t * 0.1;
    const hue = place < 0.5
      ? blend(left!, own!, smooth(0, 0.5, place))
      : blend(own!, right!, smooth(0.5, 1, place));
    // Light on a light window: colour around it, white in it.
    const pale = blend(hue, white, dark ? 0.8 : 1);
    const wide = dark ? blend(hue, pale, 0.3) : hue;
    const down = Math.sqrt(arc.radius ** 2 - along ** 2);
    for (let row = 0; row < texels.height; row++) {
      const y = area.top + (row + 0.5) * texel;
      const behind = (y - arc.radius + down) * down / arc.radius;
      const ahead = behind < 0;
      const square = behind * behind / 2;
      const core = Math.exp(-square / (ahead ? 144 : 676)) * strength * strength;
      const tail = 0.24 * Math.exp(-Math.abs(behind) / (ahead ? 90 : 190)) * strength;
      const glow = (dark ? 0.38 : 0.36) * Math.exp(-square / (ahead ? 1936 : 7056)) * strength;
      const edge = Math.min(1, dark ? 0.96 * (1 - Math.exp(-1.3 * core)) : 1.05 * (1 - Math.exp(-core)));
      const alpha = 1 - (1 - tail) * (1 - glow) * (1 - edge);
      // Nothing may be left of the light at the edges of its picture.
      const inside = smooth(area.top, area.top + 90, y) * (1 - smooth(bottom - 180, bottom, y));
      const at = (row * texels.width + column) * 4;
      for (let i = 0; i < 3; i++) {
        const under = hue[i]! * tail * (1 - glow) + wide[i]! * glow;
        pixels[at + i] = 255 * (under * (1 - edge) + pale[i]! * edge) / alpha;
      }
      pixels[at + 3] = 255 * alpha * inside;
    }
  }
  return pixels;
}
