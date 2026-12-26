import type { AdeMessageKey } from '../i18n';
import { screenPeerConfig } from '../screen/screenRelay';

export type Display = { id: string };
export type Subscription = { id: string; limit: number; display: string };

export function selectDisplay(displays: Display[], requested: string) {
  if (!Array.isArray(displays) || !displays.length || displays.length > 64 ||
    displays.some(d => typeof d?.id !== 'string' || !d.id.trim() || [...d.id].length > 256) ||
    new Set(displays.map(d => d.id)).size !== displays.length) throw new Error('no_desktop');
  // Only the initial choice may default. Do not silently switch monitors on retry.
  return requested ? displays.find(d => d.id === requested) : displays[0];
}

type Signal =
  | { type: 'displays'; ticket: string; displays: Display[]; max_displays?: number; control?: boolean }
  | { type: 'session'; ice_servers: RTCIceServer[]; display?: string; subscription?: string; control?: boolean }
  | { type: 'answer'; sdp: string }
  | { type: 'ice'; candidate: string; sdp_mid?: string; sdp_mline_index?: number }
  | { type: 'error'; code: string };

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

type Callbacks = {
  parent?: string;
  inventory?: (options: Display[], selected?: string) => void;
  opened?: (value: Subscription) => void;
  stage: (value: keyof typeof stages) => void;
  fail: (code: string) => void;
  blocked: () => void;
  // null means the Host only granted viewing. undefined suspends an existing lease.
  input?: (channel: RTCDataChannel | null | undefined) => void;
};

// Mirror workspace/screen.rs admission. Negotiating a control-capable lease
// doesn't enable input until the user explicitly takes control of a live frame.
export function viewer(ws: WebSocket, video: HTMLVideoElement, signal: AbortSignal, display: string,
  { stage, fail, blocked, input: onInput, inventory, opened, parent }: Callbacks) {
  let peer: RTCPeerConnection | undefined;
  let selected: string | undefined;
  let limit = 1;
  let allowed = false;
  let disconnect: ReturnType<typeof setTimeout> | undefined;
  let offerDeadline: ReturnType<typeof setTimeout> | undefined;
  let offer: string | undefined;
  const local: object[] = [];
  const pending: RTCIceCandidateInit[] = [];
  const send = (data: object) => {
    if (!signal.aborted && ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(data));
  };
  const publish = () => {
    if (!offer) return;
    clearTimeout(offerDeadline);
    send({ type: 'offer', sdp: offer });
    offer = undefined;
    for (const candidate of local.splice(0)) send(candidate);
  };
  signal.addEventListener('abort', () => {
    clearTimeout(offerDeadline);
    clearTimeout(disconnect);
    onInput?.(undefined);
    peer?.close();
    video.srcObject = null;
  }, { once: true });

  function start(servers: RTCIceServer[], granted?: boolean) {
    if (granted !== undefined && granted !== true) allowed = false;
    if (!allowed) onInput?.(null);
    const pc = new RTCPeerConnection(screenPeerConfig(servers));
    peer = pc;
    pc.addTransceiver('video', { direction: 'recvonly' });
    const input = pc.createDataChannel('input');
    const keyframe = () => {
      if (!signal.aborted && input.readyState === 'open') input.send(JSON.stringify({ t: 'pli' }));
    };
    const ready = () => {
      if (signal.aborted || input.readyState !== 'open') return;
      keyframe();
      if (allowed && pc.connectionState === 'connected') onInput?.(input);
    };
    input.onopen = ready;
    input.onclose = input.onerror = () => { if (!signal.aborted) fail('closed'); };
    pc.ontrack = event => {
      if (signal.aborted) return;
      video.srcObject = event.streams[0] ?? new MediaStream([event.track]);
      video.muted = true;
      void video.play().catch(error => {
        if (!signal.aborted && error.name === 'NotAllowedError') blocked();
      });
    };
    pc.onconnectionstatechange = () => {
      if (signal.aborted) return;
      clearTimeout(disconnect);
      if (pc.connectionState === 'failed') fail('relay');
      if (pc.connectionState === 'disconnected') {
        if (allowed) onInput?.(undefined);
        disconnect = setTimeout(() => fail('relay'), 8000);
      }
      if (pc.connectionState === 'connected') {
        stage('video');
        ready();
      }
    };
    pc.onicecandidate = ({ candidate }) => {
      if (candidate?.type !== 'relay') return;
      const ice = {
        type: 'ice', candidate: candidate.candidate,
        sdp_mid: candidate.sdpMid, sdp_mline_index: candidate.sdpMLineIndex,
      };
      if (!offer) send(ice);
      else {
        local.push(ice);
        publish();
      }
    };
    return pc;
  }

  function choose(message: Extract<Signal, { type: 'displays' }>) {
    if (peer || selected || typeof message.ticket !== 'string' || !message.ticket) throw new Error('closed');
    const option = selectDisplay(message.displays, display);
    selected = option?.id;
    inventory?.(message.displays, selected);
    if (!selected) throw new Error('no_desktop');
    limit = Number.isInteger(message.max_displays)
      ? Math.max(1, Math.min(4, message.displays.length, message.max_displays!)) : 1;
    if (parent && (limit < 2 || !display)) throw new Error('disabled');
    allowed = !parent && message.control === true;
    send({ type: 'select', ticket: message.ticket, display: selected, control: allowed,
      ...(parent ? { parent } : {}) });
    return message.displays;
  }

  async function negotiate(message: Extract<Signal, { type: 'session' }>) {
    if (peer || !selected || (message.display !== undefined && message.display !== selected) ||
        (parent && message.control !== false)) throw new Error('disabled');
    if (!parent && limit > 1 && typeof message.subscription === 'string' && message.subscription) {
      opened?.({ id: message.subscription, limit, display: selected });
    }
    stage('relay');
    const pc = start(message.ice_servers, message.control);
    const description = await pc.createOffer();
    if (signal.aborted) return;
    offer = description.sdp;
    await pc.setLocalDescription(description);
    // Let the browser start TURN resolution before starting the sender's
    // ICE checks. Publish on the first relay, with headroom under the
    // native sender's 15-second offer deadline even on slow networks.
    if (offer && !signal.aborted) offerDeadline = setTimeout(publish, 8500);
  }

  return async (message: Signal) => {
    if (signal.aborted) return;
    if (message.type === 'error') throw new Error(message.code);
    if (message.type === 'displays') return choose(message);
    if (message.type === 'session') return negotiate(message);
    if (message.type === 'answer' && peer) {
      await peer.setRemoteDescription({ type: 'answer', sdp: message.sdp });
      for (const candidate of pending.splice(0)) await peer.addIceCandidate(candidate);
    } else if (message.type === 'ice' && peer && message.candidate) {
      const ice = { candidate: message.candidate, sdpMid: message.sdp_mid, sdpMLineIndex: message.sdp_mline_index };
      if (peer.remoteDescription) await peer.addIceCandidate(ice);
      else pending.push(ice);
    }
  };
}
