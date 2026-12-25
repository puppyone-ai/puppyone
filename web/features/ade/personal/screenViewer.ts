import type { AdeMessageKey } from '../i18n';

export type Display = { id: string };
type Signal =
  | { type: 'displays'; ticket: string; displays: Display[]; control?: boolean }
  | { type: 'session'; ice_servers: RTCIceServer[]; control?: boolean }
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
  stage: (value: keyof typeof stages) => void;
  fail: (code: string) => void;
  blocked: () => void;
  // null means the Host only granted viewing. undefined suspends an existing lease.
  input?: (channel: RTCDataChannel | null | undefined) => void;
};

// Mirror workspace/screen.rs admission. Negotiating a control-capable lease
// doesn't enable input until the user explicitly takes control of a live frame.
export function viewer(ws: WebSocket, video: HTMLVideoElement, signal: AbortSignal, display: string,
  { stage, fail, blocked, input: onInput }: Callbacks) {
  let peer: RTCPeerConnection | undefined;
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
    if (granted === false) allowed = false;
    if (!allowed) onInput?.(null);
    if (!servers?.length) throw new Error('relay');
    const pc = new RTCPeerConnection({ iceServers: servers, iceTransportPolicy: 'relay', bundlePolicy: 'max-bundle' });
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

  return async (message: Signal) => {
    if (signal.aborted) return;
    if (message.type === 'error') throw new Error(message.code);
    if (message.type === 'displays' && !peer) {
      const selected = message.displays.find(item => item.id === display) ?? message.displays[0];
      if (!selected) throw new Error('no_desktop');
      allowed = message.control === true;
      send({ type: 'select', ticket: message.ticket, display: selected.id, control: allowed });
      return message.displays;
    }
    if (message.type === 'session' && !peer) {
      stage('relay');
      const pc = start(message.ice_servers, message.control);
      const description = await pc.createOffer();
      offer = description.sdp;
      await pc.setLocalDescription(description);
      // Let the browser start TURN resolution before starting the sender's
      // ICE checks. Publish on the first relay, with headroom under the
      // native sender's 15-second offer deadline even on slow networks.
      if (offer && !signal.aborted) offerDeadline = setTimeout(publish, 8500);
    } else if (message.type === 'answer' && peer) {
      await peer.setRemoteDescription({ type: 'answer', sdp: message.sdp });
      for (const candidate of pending.splice(0)) await peer.addIceCandidate(candidate);
    } else if (message.type === 'ice' && peer && message.candidate) {
      const ice = { candidate: message.candidate, sdpMid: message.sdp_mid, sdpMLineIndex: message.sdp_mline_index };
      if (peer.remoteDescription) await peer.addIceCandidate(ice);
      else pending.push(ice);
    }
  };
}
