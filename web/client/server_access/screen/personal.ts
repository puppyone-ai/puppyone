import { waitForPicture } from './videoFrames';
import { ScreenMeasurements } from './measurements';
import { createPeer } from '../../browser/realtime';
import type { DisplaySelection } from '@/packages/client-wasm/client_core';
import { loadedClient, loadClient } from '@/client/bindings/runtime';
import { MAX_PENDING_ICE, recoverFirstPicture, screenPeerConfig } from './screenRelay';

export type Display = { id: string };
export type Subscription = { id: string; display: string; previews: string[] };

type Signal =
  | { type: 'displays'; ticket: string; displays: Display[]; max_displays?: number; control?: boolean }
  | { type: 'session'; ice_servers: RTCIceServer[]; display?: string; subscription?: string; control?: boolean }
  | { type: 'answer'; sdp: string }
  | { type: 'ice'; candidate: string; sdp_mid?: string; sdp_mline_index?: number }
  | { type: 'error'; code: string };

export type Callbacks = {
  allowControl?: boolean;
  parent?: string;
  inventory?: (options: Display[], selected?: string) => void;
  opened?: (value: Subscription) => void;
  stage: (value: 'signaling' | 'relay' | 'video') => void;
  fail: (code: string) => void;
  blocked: () => void;
  playing: () => void;
  // null means the Server only granted viewing. undefined suspends an existing lease.
  input?: (channel: RTCDataChannel | null | undefined) => void;
};

// The shared client selects the monitor and confirms the authenticated receipt.
// Negotiating a control-capable lease does not enable input until the user explicitly takes control of a live frame.
export function viewer(ws: WebSocket, video: HTMLVideoElement, signal: AbortSignal, display: string,
  { stage, fail, blocked, playing, input: onInput, inventory, opened, parent, allowControl = true }: Callbacks) {
  let peer: RTCPeerConnection | undefined;
  let selection: DisplaySelection | undefined;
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
    selection?.free();
    selection = undefined;
    onInput?.(undefined);
    local.length = pending.length = 0;
    peer?.close();
    video.srcObject = null;
  }, { once: true });

  function start(servers: RTCIceServer[]) {
    if (!allowed) onInput?.(null);
    const pc = createPeer(screenPeerConfig(servers));
    peer = pc;
    pc.addTransceiver('video', { direction: 'recvonly' });
    const input = pc.createDataChannel('input');
    let cancelStartup: (() => void) | undefined;
    let published = false;
    let firstPicture = false;
    // Only an admitted secondary may defer its first-picture deadline.
    // A fresh explicit suspension does not count as a picture or enable input.
    const measurements = new ScreenMeasurements(pc, input, video, undefined, parent ? () => {
      if (!signal.aborted && !firstPicture && pc.connectionState === 'connected') stage('video');
    } : undefined);
    signal.addEventListener('abort', () => {
      cancelStartup?.();
      measurements.close();
    }, { once: true });
    const ready = () => {
      if (signal.aborted || input.readyState !== 'open') return;
      cancelStartup ??= recoverFirstPicture(input, () => signal.aborted || firstPicture);
      if (allowed && !published && pc.connectionState === 'connected') {
        published = true;
        onInput?.(input);
      }
    };
    input.onopen = ready;
    input.onclose = input.onerror = () => { if (!signal.aborted) fail('closed'); };
    pc.ontrack = event => {
      if (signal.aborted) return;
      const stream = event.streams[0] ?? new MediaStream([event.track]);
      video.srcObject = stream;
      waitForPicture(video, stream, signal, () => {
        firstPicture = true;
        playing();
      });
      video.muted = true;
      measurements.observeVideo();
      void video.play().catch(error => {
        if (!signal.aborted && error.name === 'NotAllowedError') blocked();
      });
    };
    pc.onconnectionstatechange = () => {
      if (signal.aborted) return;
      clearTimeout(disconnect);
      if (pc.connectionState === 'failed') fail('relay');
      if (pc.connectionState === 'disconnected') {
        published = false;
        if (allowed) onInput?.(undefined);
        disconnect = setTimeout(() => fail('relay'), 8000);
      }
      if (pc.connectionState === 'connected') {
        stage('video');
        ready();
      }
    };
    pc.onicecandidate = ({ candidate }) => {
      if (signal.aborted || candidate?.type !== 'relay') return;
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

  async function choose(message: Extract<Signal, { type: 'displays' }>) {
    const client = loadedClient() ?? await loadClient();
    if (signal.aborted) return;
    if (peer || selection || typeof message.ticket !== 'string' || !message.ticket) throw new Error('closed');
    const hello = JSON.stringify({
      displays: message.displays, max_displays: message.max_displays, control: message.control === true,
    });
    const displays: Display[] = JSON.parse(client.screen_inventory(hello));
    try {
      selection = new client.DisplaySelection(hello, display || undefined, allowControl, !!parent);
    } catch (error) {
      // Keep the remaining screens available for a deliberate new choice.
      inventory?.(displays);
      throw error;
    }
    inventory?.(displays, selection.display);
    if (signal.aborted) return;
    send({ type: 'select', ticket: message.ticket, display: selection.display, control: selection.control,
      ...(parent ? { parent } : {}) });
    return displays;
  }

  async function negotiate(message: Extract<Signal, { type: 'session' }>) {
    if (peer || !selection) throw new Error('disabled');
    const receipt = JSON.stringify({
      display: message.display, control: message.control, subscription: message.subscription,
    });
    const grant: { control: boolean; group?: Subscription } = JSON.parse(selection.confirm_session(receipt));
    allowed = grant.control === true;
    selection.free();
    selection = undefined;
    const pc = start(message.ice_servers);
    if (grant.group) opened?.(grant.group);
    stage('relay');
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
      for (const candidate of pending.splice(0)) {
        if (signal.aborted) return;
        await peer.addIceCandidate(candidate);
      }
    } else if (message.type === 'ice' && peer && message.candidate) {
      const ice = { candidate: message.candidate, sdpMid: message.sdp_mid, sdpMLineIndex: message.sdp_mline_index };
      if (peer.remoteDescription) await peer.addIceCandidate(ice);
      else if (pending.length < MAX_PENDING_ICE) pending.push(ice);
      else throw new Error('relay');
    }
  };
}

/** Keep asynchronous negotiation messages ordered for this admission only. */
export function attachViewer(ws: WebSocket, video: HTMLVideoElement, signal: AbortSignal, display: string,
  options: Callbacks) {
  const accept = viewer(ws, video, signal, display, options);
  let queue = Promise.resolve();
  ws.onmessage = event => {
    queue = queue.then(async () => {
      if (!signal.aborted) await accept(JSON.parse(event.data));
    }).catch(error => { if (!signal.aborted) options.fail(error.message); });
  };
  ws.onclose = event => {
    if (signal.aborted) return;
    // Policy and authorization failures must never be treated as transport loss.
    if (event.code === 4402) options.fail('desktop_plan_required');
    else if (event.code === 4003) options.fail('offline');
    else if (event.code === 1008 || event.code >= 4000) options.fail('denied');
    else options.fail('closed');
  };
}
