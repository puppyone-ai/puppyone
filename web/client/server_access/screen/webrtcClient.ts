'use client';

/**
 * Cloud Screen over WebRTC — the web twin of the desktop's
 * `screen/transport/webrtc` (H.264 video in, DataChannel `"input"` out).
 *
 * Signaling is NDJSON over `/workbench/screen/signal` with the session's
 * single-use ticket (`puppyone.screen.signal.v1`); no picture passes through
 * the API server. We offer (recvonly video + `"input"` channel), the
 * sandbox streamer answers; ICE trickles both ways. If no frame arrives
 * within 12 s, or the streamer reports an error, the caller falls back to
 * RFB with a fresh ticket, as the desktop does.
 */
import { ticketSocket } from '../api';
import { createPeer, peerSupported } from '../../browser/realtime';
import { MAX_PENDING_ICE, recoverFirstPicture, relaysForScreen, screenPeerConfig } from './screenRelay';
import type { RfbCommand } from './keys';
import type { ScreenSessionTicket } from '../../application/screen/ticket';
import type { ScreenDiagnostics } from './diagnostics';
import { observeVideoFrames } from './videoFrames';
import { ScreenMeasurements } from './measurements';

export const SIGNAL_PROTOCOL = 'puppyone.screen.signal.v1';
export const FIRST_FRAME_TIMEOUT_MS = 12_000;

export type IceServerSpec = NonNullable<ScreenSessionTicket['ice_servers']>[number];

/** `POST /screen/session` (with `transports`, `signal_protocol`, `ice_servers` for WebRTC). */
export type WebRtcScreenTicket = ScreenSessionTicket;

/** The common surface of the RFB and WebRTC screen clients. */
export interface ScreenTransportClient {
  sendCommand(cmd: RfbCommand): void;
  close(): void;
}

export interface WebRtcClientCallbacks {
  onConnected: (width: number, height: number) => void;
  /** A decoded frame is ready on `video` (draw it). */
  onVideoFrame: (video: HTMLVideoElement) => void;
  onStats?: (stats: ScreenDiagnostics) => void;
  /** `beforeFirstFrame` = never showed a picture: fall back to RFB. */
  onDisconnected: (reason: string, beforeFirstFrame: boolean, denied?: true) => void;
}

export interface WebRtcDeps {
  socket?: (url: string, protocols: string[]) => WebSocket;
  peer?: (config: RTCConfiguration) => RTCPeerConnection;
  video?: () => HTMLVideoElement;
}

/** Availability of this browser's WebRTC adapter. Admission belongs to Application. */
export function supportsWebRtc(ticket: WebRtcScreenTicket): boolean {
  return peerSupported() && relaysForScreen(ticket.ice_servers).length > 0;
}

/** Desktop `encode_input_command`: compact DataChannel JSON. */
export function encodeInputCommand(cmd: RfbCommand | { kind: 'control'; enabled: boolean }): string {
  switch (cmd.kind) {
    case 'control':
      return JSON.stringify({ t: 'control', enabled: cmd.enabled });
    case 'pointer':
      return JSON.stringify({ t: 'p', m: cmd.mask, x: cmd.x, y: cmd.y });
    case 'key':
      return JSON.stringify({ t: 'k', d: cmd.down, s: cmd.keysym });
    case 'resize':
      return JSON.stringify({ t: 'r', w: cmd.width, h: cmd.height });
  }
}

function defaultVideo(): HTMLVideoElement {
  const video = document.createElement('video');
  video.muted = true;
  video.autoplay = true;
  video.playsInline = true;
  return video;
}

type SignalMessage = Record<string, unknown> & { type?: string };

export class WebRtcScreenClient implements ScreenTransportClient {
  private readonly ws: WebSocket;
  private readonly pc: RTCPeerConnection;
  private readonly dc: RTCDataChannel;
  private readonly video: HTMLVideoElement;
  private pendingIce: RTCIceCandidateInit[] = [];
  private remoteSet = false;
  private pendingResize: RfbCommand | null = null;
  private firstFrame = false;
  private closed = false;
  private watchdog: ReturnType<typeof setTimeout>;
  private stopFrames?: () => void;
  private readonly measurements: ScreenMeasurements;
  private cancelStartup?: () => void;

  constructor(
    projectId: string,
    ticket: WebRtcScreenTicket,
    private readonly callbacks: WebRtcClientCallbacks,
    deps: WebRtcDeps = {},
  ) {
    this.video = (deps.video ?? defaultVideo)();
    this.pc = (deps.peer ?? createPeer)(
      screenPeerConfig(ticket.ice_servers),
    );
    try {
      this.pc.addTransceiver('video', { direction: 'recvonly' });
      this.dc = this.pc.createDataChannel('input');
      this.ws = ticketSocket(['screens.signal', projectId], [
        ticket.signal_protocol ?? SIGNAL_PROTOCOL,
        `${ticket.ticket_protocol_prefix}${ticket.ticket}`,
      ], deps.socket);
    } catch (error) {
      this.pc.close();
      throw error;
    }
    this.watchdog = setTimeout(() => {
      if (!this.firstFrame) this.end('WebRTC timeout');
    }, FIRST_FRAME_TIMEOUT_MS);
    this.measurements = new ScreenMeasurements(this.pc, this.dc, this.video, callbacks.onStats);
    this.wirePeer();
    this.wireSocket();
  }

  private wirePeer() {
    this.pc.onicecandidate = event => {
      const c = event.candidate;
      if (this.closed || !c?.candidate || c.type !== 'relay') return;
      this.signal({
        type: 'ice',
        candidate: c.candidate,
        ...(c.sdpMid != null ? { sdp_mid: c.sdpMid } : {}),
        ...(c.sdpMLineIndex != null ? { sdp_mline_index: c.sdpMLineIndex } : {}),
      });
    };
    this.pc.onconnectionstatechange = () => {
      if (this.closed) return;
      const state = this.pc.connectionState;
      if (state === 'failed' || state === 'disconnected') this.end(`WebRTC ${state}`);
    };
    this.pc.ontrack = event => {
      if (this.closed) return;
      const stream = event.streams[0] ?? new MediaStream([event.track]);
      this.video.srcObject = stream;
      void this.video.play().catch(() => {});
      this.stopFrames ??= observeVideoFrames(this.video, () => this.renderFrame());
    };
    this.dc.onopen = () => {
      if (this.closed) return;
      // Flush a resolution chosen before the channel opened.
      if (this.pendingResize) this.sendText(encodeInputCommand(this.pendingResize));
      this.pendingResize = null;
      this.cancelStartup ??= recoverFirstPicture(this.dc, () => this.firstFrame || this.closed);
    };
  }

  private wireSocket() {
    this.ws.onopen = () => {
      if (!this.closed) void this.offer();
    };
    this.ws.onmessage = event => {
      if (this.closed) return;
      for (const line of String(event.data).split('\n')) {
        if (this.closed) return;
        if (!line.trim()) continue;
        try {
          void this.onSignal(JSON.parse(line) as SignalMessage);
        } catch {
          // Ignore malformed signaling lines.
        }
      }
    };
    this.ws.onclose = event => {
      if (event.code === 1008) {
        this.end('Screen access denied', true);
        return;
      }
      // Signaling may close once media flows; only fatal before the answer.
      if (!this.remoteSet) this.end('Signal closed');
    };
  }

  private async offer() {
    try {
      const offer = await this.pc.createOffer();
      if (this.closed) return;
      await this.pc.setLocalDescription(offer);
      if (!this.closed) this.signal({ type: 'offer', sdp: offer.sdp ?? '' });
    } catch {
      this.end('WebRTC offer failed');
    }
  }

  private async onSignal(msg: SignalMessage) {
    switch (msg.type) {
      case 'answer':
        try {
          await this.pc.setRemoteDescription({ type: 'answer', sdp: String(msg.sdp ?? '') });
          if (this.closed) return;
          this.remoteSet = true;
          for (const candidate of this.pendingIce.splice(0)) await this.pc.addIceCandidate(candidate).catch(() => {});
        } catch {
          this.end('WebRTC answer rejected');
        }
        break;
      case 'ice': {
        const candidate: RTCIceCandidateInit = {
          candidate: String(msg.candidate ?? ''),
          sdpMid: typeof msg.sdp_mid === 'string' ? msg.sdp_mid : null,
          sdpMLineIndex: typeof msg.sdp_mline_index === 'number' ? msg.sdp_mline_index : null,
        };
        if (this.remoteSet) await this.pc.addIceCandidate(candidate).catch(() => {});
        else if (this.pendingIce.length < MAX_PENDING_ICE) this.pendingIce.push(candidate);
        else this.end('Too many pending ICE candidates');
        break;
      }
      case 'error':
        this.end(typeof msg.message === 'string' && msg.message ? msg.message : String(msg.code ?? 'streamer error'));
        break;
      default:
        break;
    }
  }

  private renderFrame() {
    if (!this.firstFrame) {
      this.firstFrame = true;
      clearTimeout(this.watchdog);
      this.callbacks.onConnected(this.video.videoWidth, this.video.videoHeight);
    }
    if (this.closed) return;
    this.measurements.frame();
    this.callbacks.onVideoFrame(this.video);
  }

  private signal(msg: Record<string, unknown>) {
    if (this.ws.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(msg));
  }

  private sendText(text: string): boolean {
    if (this.closed || this.dc.readyState !== 'open') return false;
    try {
      this.dc.send(text);
      return true;
    } catch {
      return false;
    }
  }

  sendCommand(cmd: RfbCommand): void {
    if (this.closed) return;
    const sent = this.sendText(encodeInputCommand(cmd));
    if (cmd.kind === 'resize') this.pendingResize = sent ? null : cmd;
  }

  private end(reason: string, denied = false) {
    if (this.closed) return;
    const beforeFirstFrame = !this.firstFrame;
    this.close();
    if (denied) this.callbacks.onDisconnected(reason, beforeFirstFrame, true);
    else this.callbacks.onDisconnected(reason, beforeFirstFrame);
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    clearTimeout(this.watchdog);
    this.cancelStartup?.();
    this.measurements.close();
    this.stopFrames?.();
    this.pendingIce.length = 0;
    this.pendingResize = null;
    try {
      this.signal({ type: 'bye' });
    } catch {
      // Closing the peer and clearing the display must still happen.
    }
    try {
      this.ws.close(1000);
    } catch {
      // Already closed.
    }
    this.pc.close();
    this.video.srcObject = null;
  }
}
