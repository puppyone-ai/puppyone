'use client';

import React from 'react';
import { Terminal } from 'lucide-react';
import { providerMark } from '@/lib/providerMarks';

type MarkProps = {
  brand: string;
  dark?: boolean;
  size: number;
  variant: 'navigation' | 'launcher' | 'brand';
  compact?: boolean;
  lit?: boolean;
  color?: string;
  slotSize?: number;
};

function logoScale(mark: NonNullable<ReturnType<typeof providerMark>>, variant: MarkProps['variant'], compact: boolean) {
  if (variant === 'launcher') return compact ? mark.launcher.compactScale : mark.launcher.scale;
  return variant === 'navigation' ? mark.navigation.scale : 1;
}

export function ProviderLogo({
  brand, dark = false, size, variant, compact = false, lit = false, color = 'currentColor', slotSize = size,
}: MarkProps) {
  const mark = providerMark(brand);
  if (!mark) return <Terminal aria-hidden="true" size={size} />;
  const launcher = mark.launcher;
  const launch = variant === 'launcher';
  const src = mark[variant][dark ? 'dark' : 'light'];
  const pixels = size * logoScale(mark, variant, compact);
  const masked = variant === 'navigation' || (launch && launcher.template);
  const mask = `url("${src}")`;
  const style = launch ? {
    borderRadius: launcher.radius ?? (compact ? 3 : 4),
    opacity: lit ? 1 : launcher.opacity ?? (compact ? 0.78 : 0.72),
    backgroundColor: launcher.backing ?? undefined,
  } : {};

  return (
    <span className={launch ? 'ade-agent-launcher' : 'ade-agent-slot'}
      data-navigation={variant === 'navigation' || undefined}
      style={{ width: slotSize, height: slotSize, ...style }} aria-hidden="true">
      {masked ? (
        <span className="ade-agent-mask" style={{
          width: pixels, height: pixels, backgroundColor: color, WebkitMaskImage: mask, maskImage: mask,
        }} />
      ) : (
        <img src={src} alt="" draggable={false} width={pixels} height={pixels}
          className="ade-agent-picture" style={{ width: pixels, height: pixels }} />
      )}
    </span>
  );
}

export function AgentTileGlyph(props: Pick<MarkProps, 'brand' | 'dark' | 'size'>) {
  return <ProviderLogo {...props} variant="navigation" color="var(--po-text-muted)" />;
}

export function AgentMonoMark({ brand, size = 14 }: { brand: string; size?: number }) {
  return <ProviderLogo brand={brand} variant="navigation" size={size} />;
}

export function AgentLauncherIcon(props: Pick<MarkProps, 'brand' | 'dark' | 'compact' | 'lit'>) {
  return <ProviderLogo {...props} variant="launcher" size={props.compact ? 14 : 18} />;
}

/** The workspace reserves a full slot for the smaller pane title glyph. */
export function ProviderMark({ id, placement = 'sidebar', size }: {
  id?: string;
  size?: number;
  placement?: 'sidebar' | 'title' | 'picker';
}) {
  const picker = placement === 'picker';
  const slot = size ?? (picker ? 12 : 16);
  const brand = id?.trim().toLowerCase().replace(/^acp[:/.-]/, '') ?? '';
  if (!providerMark(brand)) {
    return (
      <span className="ade-agent-slot" data-navigation={!picker || undefined}
        style={{ width: slot, height: slot }} aria-hidden="true">
        {brand.slice(0, 1).toUpperCase() || '·'}
      </span>
    );
  }
  return (
    <ProviderLogo brand={brand} variant={picker ? 'brand' : 'navigation'}
      size={placement === 'title' ? 14 : slot} slotSize={slot} color="var(--po-text-muted)" />
  );
}
