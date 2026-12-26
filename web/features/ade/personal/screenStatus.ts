import type { AdeMessageKey } from '../i18n';

export const stages = {
  signaling: { label: 'device.connecting', error: 'device.screenSignal', wait: 20000 },
  relay: { label: 'device.relayConnecting', error: 'device.screenRelay', wait: 65000 },
  video: { label: 'device.videoConnecting', error: 'device.screenVideo', wait: 15000 },
} as const;

export function screenFailure(code?: string): AdeMessageKey {
  switch (code) {
    case 'desktop_plan_required': return 'device.paid';
    case 'disabled': return 'device.screenDisabled';
    case 'busy': return 'device.screenBusy';
    case 'no_desktop': case 'display': return 'device.noDisplay';
    case 'relay_unavailable': case 'relay': return 'device.screenRelay';
    case 'offline': case 'closed': return 'device.screenSignal';
    default: return 'device.screenError';
  }
}
