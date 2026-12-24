'use client';

// Navigation uses a single muted silhouette. Launchers can show brand artwork.
import React from 'react';
import type { CardProvider } from './sidebar/sidebarHelpers';

interface BrandSpec {
  light: string;
  dark: string;
  launcherSvg: string | null;
  launcherSvgScale: number;
  opticalScale: number;
  launcherRadius: number | null;
  launcherOpacity: number | null;
}

const DIR = '/icons/agents/';
const PANE_MARK_SIZE = 14;

const BRANDS: Record<CardProvider, BrandSpec> = {
  hosted: {
    light: `${DIR}built-in-agent.svg`,
    dark: `${DIR}built-in-agent-dark.svg`,
    launcherSvg: null,
    launcherSvgScale: 1,
    opticalScale: 1,
    launcherRadius: 5,
    launcherOpacity: 1,
  },
  codex: {
    light: `${DIR}codex-light.png`,
    dark: `${DIR}codex-dark.png`,
    launcherSvg: `${DIR}chatgpt-mark.svg`,
    launcherSvgScale: 1,
    opticalScale: 1,
    launcherRadius: 4,
    launcherOpacity: 0.9,
  },
  claude: {
    light: `${DIR}claude-code.svg`,
    dark: `${DIR}claude-code.svg`,
    launcherSvg: null,
    launcherSvgScale: 1,
    opticalScale: 0.84,
    launcherRadius: null,
    launcherOpacity: null,
  },
  copilot: {
    light: `${DIR}github-copilot.svg`,
    dark: `${DIR}github-copilot-dark.svg`,
    launcherSvg: `${DIR}github-copilot.svg`,
    launcherSvgScale: 0.92,
    opticalScale: 1,
    launcherRadius: null,
    launcherOpacity: 0.9,
  },
};

/** One-colour drawing: the SVG's shape filled with `color`. */
function MaskGlyph({ src, size, color }: { src: string; size: number; color: string }) {
  const url = `url("${src}")`;
  return (
    <span
      aria-hidden="true"
      className="ade-agent-mask"
      style={{ width: size, height: size, backgroundColor: color, WebkitMaskImage: url, maskImage: url }}
    />
  );
}

function BrandPicture({ src, size, opacity }: { src: string; size: number; opacity?: number }) {
  return (
    <img
      src={src}
      alt=""
      aria-hidden="true"
      draggable={false}
      width={size}
      height={size}
      className="ade-agent-picture"
      style={{ width: size, height: size, opacity }}
    />
  );
}

function Slot({ size, children, navigation }: { size: number; navigation?: boolean; children: React.ReactNode }) {
  return (
    <span className="ade-agent-slot" data-navigation={navigation || undefined} style={{ width: size, height: size }}>
      {children}
    </span>
  );
}

/**
 * Composer trigger (`compact`, 14px) and Agent menu rows (18px): `launcher_icon`.
 * `lit` (menu open, row chosen) shows the mark at full strength.
 */
export function AgentLauncherIcon({
  brand,
  dark,
  compact,
  lit = false,
}: {
  brand: CardProvider;
  dark: boolean;
  compact: boolean;
  lit?: boolean;
}) {
  const spec = BRANDS[brand];
  const size = compact ? 14 : 18;
  const radius = spec.launcherRadius ?? (compact ? 3 : 4);
  const opacity = lit ? 1 : (spec.launcherOpacity ?? (compact ? 0.78 : 0.72));
  return (
    <span
      className="ade-agent-launcher"
      style={{ width: size, height: size, borderRadius: radius, opacity }}
    >
      {spec.launcherSvg ? (
        <MaskGlyph src={spec.launcherSvg} size={size * spec.launcherSvgScale} color="currentColor" />
      ) : (
        <BrandPicture src={dark ? spec.dark : spec.light} size={size * spec.opticalScale} />
      )}
    </span>
  );
}

const navigationIcons: Record<string, string> = {
  'antigravity': 'antigravity', 'agy': 'antigravity', 'gemini': 'gemini', 'gemini-cli': 'gemini',
  'pi': 'pi-monochrome', 'cursor': 'cursor-monochrome', 'opencode': 'opencode',
  'claude': 'claude-code', 'claude-code': 'claude-code', 'codex': 'chatgpt-mark', 'openai': 'chatgpt-mark',
  'copilot': 'github-copilot', 'github-copilot': 'github-copilot',
  'puppyone': 'built-in-agent', 'puppyone-agent': 'built-in-agent', 'hosted': 'built-in-agent',
  'built-in-agent': 'built-in-agent',
};

/** Sidebar and title marks use one ink. Keep full colour for the picker. */
export function ProviderMark({ id, placement = 'sidebar', size: override }: {
  id?: string;
  size?: number;
  placement?: 'sidebar' | 'title' | 'picker';
}) {
  const picker = placement === 'picker';
  // Keep the title aligned while drawing the smaller pane mark in its slot.
  const slot = override ?? (picker ? 12 : 16);
  const size = placement === 'title' ? PANE_MARK_SIZE : slot;
  const key = id?.toLowerCase().replace(/^acp[:/.-]/, '') || '';
  const name = Object.hasOwn(navigationIcons, key) ? navigationIcons[key] : undefined;
  const artwork = !picker && name === 'antigravity' ? 'antigravity-monochrome' : name;
  const src = DIR + artwork + '.svg';
  return <Slot size={slot} navigation={!picker}>
    {!name && <span aria-hidden>{key.slice(0, 1).toUpperCase() || '·'}</span>}
    {name && picker && name === 'antigravity' && <BrandPicture src={src} size={size} opacity={1} />}
    {name && (!picker || name !== 'antigravity') &&
      <MaskGlyph src={src} size={size} color={picker ? 'currentColor' : 'var(--po-text-muted)'} />}
  </Slot>;
}
