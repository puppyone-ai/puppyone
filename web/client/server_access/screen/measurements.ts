import { fitRect } from './keys';
import { observeVideoFrames } from './videoFrames';
import { channelReport, type ScreenDiagnostics } from './diagnostics';

type Sink = (stats: ScreenDiagnostics) => void;
type Counters = { at: number; bytes: number; frames: number; seconds: number };
const MAX_AGE = 3000;
// A local ordinal separates previews and reconnects without logging display IDs.
let nextStream = 0;

/** The same one-second measurement window for Cloud and personal video.
 * No identifiers, candidates, input data, or raw reports leave the peer. */
export class ScreenMeasurements {
  private readonly started = performance.now();
  private firstFrameMs?: number;
  private lastPaint?: number;
  private maxPaintGapMs?: number;
  private frames = 0;
  private since = 0;
  private timer?: ReturnType<typeof setInterval>;
  private measuring = false;
  private closed = false;
  private sender?: { report: ScreenDiagnostics['sender']; at: number };
  private pending?: { n: number; at: number };
  private sequence = 0;
  private roundTrip?: { ms: number; at: number };
  private previous?: Counters;
  private stopFrames?: () => void;
  private readonly trace: number;

  constructor(
    private readonly pc: RTCPeerConnection,
    private readonly channel: RTCDataChannel,
    private readonly video: HTMLVideoElement,
    private readonly sink?: Sink,
    private readonly onPreviewPause?: () => void,
  ) {
    let trace = false;
    try { trace = sessionStorage.getItem('puppyone.screen.diagnostics') === '1'; } catch { /* optional */ }
    this.trace = trace ? ++nextStream : 0;
    if (sink || trace || onPreviewPause) channel.onmessage = event => this.receive(event.data);
  }

  private receive(data: unknown) {
    if (this.closed) return;
    const message = channelReport(data);
    if (!message) return;
    const now = performance.now();
    if (message.kind === 'pong') {
      if (this.pending?.n !== message.n) return;
      const ms = now - this.pending.at;
      this.pending = undefined;
      if (ms >= 0 && ms < MAX_AGE) this.roundTrip = { ms: Math.round(ms * 10) / 10, at: now };
      return;
    }
    if (message.report.budgetKbps === 0) this.onPreviewPause?.();
    // Listening for preview suspension does not opt a viewer into diagnostics.
    if (!this.sink && !this.trace) return;
    this.sender = { report: message.report, at: now };
    if (!message.probe || this.channel.readyState !== 'open' || this.channel.bufferedAmount >= 4096
      || (this.pending && now - this.pending.at < MAX_AGE)
      || (this.roundTrip && now - this.roundTrip.at < 1000)) return;
    const n = (this.sequence + 1) >>> 0;
    this.sequence = n;
    this.pending = { n, at: now };
    try { this.channel.send(JSON.stringify({ t: 'ping', n })); } catch { /* optional telemetry */ }
  }

  /** The Cloud canvas already counts fresh video frames and calls frame directly. */
  frame() {
    if (this.closed || (!this.sink && !this.trace)) return;
    const now = performance.now();
    if (this.lastPaint !== undefined) {
      this.maxPaintGapMs = Math.max(this.maxPaintGapMs ?? 0, now - this.lastPaint);
    }
    this.lastPaint = now;
    if (this.firstFrameMs === undefined) {
      this.since = now;
      this.firstFrameMs = Math.round(this.since - this.started);
      this.timer = setInterval(() => void this.emit(), 1000);
    }
    this.frames++;
  }

  /** A personal display is a video element. Avoid a second animation loop
   * unless diagnostics were requested, and never change the playback lease. */
  observeVideo() {
    if (this.closed || (!this.sink && !this.trace) || this.stopFrames) return;
    this.stopFrames = observeVideoFrames(this.video, () => this.frame());
  }

  private inbound(entry: RTCInboundRtpStreamStats, stats: ScreenDiagnostics) {
    const { bytesReceived, framesDecoded, totalDecodeTime, timestamp, freezeCount, totalFreezesDuration } = entry;
    if (freezeCount != null && Number.isSafeInteger(freezeCount) && freezeCount >= 0) stats.freezeCount = freezeCount;
    if (totalFreezesDuration != null && Number.isFinite(totalFreezesDuration) && totalFreezesDuration >= 0) {
      stats.totalFreezesMs = Math.round(totalFreezesDuration * 1000);
    }
    // A browser can omit timing counters on the first report or while idle.
    // Preserve the byte count independently, even when the rate rounds to zero.
    if (bytesReceived == null || !Number.isSafeInteger(bytesReceived) || bytesReceived < 0) return;
    stats.videoPayloadBytes = bytesReceived;
    if (framesDecoded == null || totalDecodeTime == null) return;
    const previous = this.previous;
    this.previous = { at: timestamp, bytes: bytesReceived, frames: framesDecoded, seconds: totalDecodeTime };
    if (!previous || timestamp <= previous.at || bytesReceived < previous.bytes
      || framesDecoded < previous.frames || totalDecodeTime < previous.seconds) return;
    const ms = timestamp - previous.at;
    const frames = framesDecoded - previous.frames;
    stats.receivedKbps = Math.round((bytesReceived - previous.bytes) * 8 / ms);
    stats.decodedFps = Math.round(frames * 1000 / ms);
    if (frames) stats.decodeUs = Math.round((totalDecodeTime - previous.seconds) * 1e6 / frames);
  }

  private async emit() {
    if (this.closed || this.measuring) return;
    this.measuring = true;
    const now = performance.now();
    const stats: ScreenDiagnostics = {
      transport: 'webrtc', encoding: 'H.264', continuousUpdates: false, fenceSupported: false,
      fps: Math.round(this.frames * 1000 / Math.max(1, now - this.since)), rttMs: null,
      videoWidth: this.video.videoWidth, videoHeight: this.video.videoHeight, firstFrameMs: this.firstFrameMs,
    };
    if (this.maxPaintGapMs !== undefined) stats.maxPaintGapMs = Math.round(this.maxPaintGapMs);
    this.maxPaintGapMs = undefined;
    // Personal screens are presented in this element. The hidden decoder
    // behind the Cloud canvas has no on-screen bounds to report.
    if (this.stopFrames && this.trace) {
      const { width, height } = this.video.getBoundingClientRect();
      const fit = fitRect(width, height, this.video.videoWidth, this.video.videoHeight);
      const scale = this.video.ownerDocument.defaultView?.devicePixelRatio;
      if (fit && scale && Number.isFinite(scale) && scale > 0) {
        stats.paintWidth = Math.round(fit.width * scale);
        stats.paintHeight = Math.round(fit.height * scale);
      }
    }
    this.frames = 0;
    this.since = now;
    try {
      const report = await this.pc.getStats();
      report.forEach(entry => {
        if (entry.type === 'candidate-pair' && entry.state === 'succeeded' && entry.nominated
          && Number.isFinite(entry.currentRoundTripTime) && entry.currentRoundTripTime >= 0) {
          stats.rttMs = Math.round(entry.currentRoundTripTime * 1000);
        }
        if (entry.type === 'inbound-rtp' && entry.kind === 'video') this.inbound(entry, stats);
      });
    } catch {
      // Displayed frames and sender telemetry do not require ICE statistics.
    } finally {
      this.measuring = false;
    }
    if (this.closed) return;
    const end = performance.now();
    stats.sender = this.sender && end - this.sender.at <= MAX_AGE ? this.sender.report : undefined;
    if (this.roundTrip && end - this.roundTrip.at <= MAX_AGE) stats.inputRttMs = this.roundTrip.ms;
    if (this.trace) console.info('screen.webrtc.sample', JSON.stringify({ stream: this.trace, ...stats }));
    this.sink?.(stats);
  }

  close() {
    this.closed = true;
    clearInterval(this.timer);
    this.stopFrames?.();
    if (this.sink || this.trace || this.onPreviewPause) this.channel.onmessage = null;
  }
}
