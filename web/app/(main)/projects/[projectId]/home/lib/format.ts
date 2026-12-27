import { AGENT_ICONS } from './constants';

/** Resolve the icon string stored on an agent into an emoji to render.
 *  Numeric inputs are mapped through `AGENT_ICONS`; everything else is
 *  treated as already-rendered emoji text. Falls back to 🤖. */
export function parseAgentIcon(icon: string | null) {
  if (!icon) return '🤖';
  if (/^\d+$/.test(icon)) return AGENT_ICONS[parseInt(icon, 10) % AGENT_ICONS.length];
  return icon;
}
