import type { AdeMessageKey } from '../i18n';

export const stages = {
  signaling: 'device.connecting',
  relay: 'device.relayConnecting',
  video: 'device.videoConnecting',
} as const;

export function screenFailure(code?: string): AdeMessageKey {
  switch (code) {
    case 'desktop_plan_required': return 'device.paid';
    case 'disabled': return 'device.screenDisabled';
    case 'busy': return 'device.screenBusy';
    case 'display_disconnected': return 'device.displayDisconnected';
    case 'video': return 'device.screenVideo';
    case 'no_desktop': case 'display': return 'device.noDisplay';
    case 'relay_unavailable': case 'relay': return 'device.screenRelay';
    case 'offline': return 'device.offline';
    case 'denied': return 'device.denied';
    case 'signaling': case 'closed': return 'device.screenSignal';
    default: return 'device.screenError';
  }
}
