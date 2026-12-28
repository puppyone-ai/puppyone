/** Screen Access reports what the viewer displayed separately from what the Server encoded. */
export interface ScreenDiagnostics {
  transport: 'rfb' | 'webrtc';
  fps: number;
  rttMs: number | null;
  encoding: string;
  continuousUpdates: boolean;
  fenceSupported: boolean;
  sender?: SenderReport;
  firstFrameMs?: number;
  /** Largest interval between distinct paints in the sample. Includes idle time. */
  maxPaintGapMs?: number;
  /** Cumulative receive counters when the browser provides them. */
  freezeCount?: number;
  totalFreezesMs?: number;
  inputRttMs?: number;
  videoWidth?: number;
  videoHeight?: number;
  /** Device pixels occupied by an aspect-fit video, excluding letterboxing. */
  paintWidth?: number;
  paintHeight?: number;
  receivedKbps?: number;
  /** Latest cumulative inbound video RTP payload counter, excluding TURN overhead. */
  videoPayloadBytes?: number;
  decodedFps?: number;
  decodeUs?: number;
}

interface SenderReport {
  encoderFps: number;
  width?: number;
  height?: number;
  fpsLimit?: number;
  skipped?: number;
  coalesced?: number;
  /** Zero is a supervised preview pause. Missing means no shared cap was reported. */
  budgetKbps?: number;
  targetKbps?: number;
  lossPermille?: number;
  captureUs?: number;
  encodeUs?: number;
  writeUs?: number;
}

function counter(value: unknown, limit = 0xffffffff) {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 && value <= limit
    ? value : undefined;
}

/** The data channel is also used for input. Ignore unrelated and oversized messages. */
export function channelReport(text: unknown) {
  if (typeof text !== 'string' || text.length > 1024) return;
  try {
    const data = JSON.parse(text);
    if (data?.t === 'pong') {
      const n = counter(data.n);
      if (n !== undefined) return { kind: 'pong' as const, n };
    }
    if (data?.t !== 's') return;
    const encoderFps = counter(data.fps, 240);
    if (encoderFps === undefined) return;
    const budgetKbps = counter(data.budget_kbps);
    if (budgetKbps === 0 && (data.br !== 0 || data.fps_limit !== 0)) return;
    const report: SenderReport = {
      encoderFps,
      width: counter(data.w, 65535) || undefined,
      height: counter(data.h, 65535) || undefined,
      fpsLimit: counter(data.fps_limit, 60) || undefined,
      skipped: counter(data.skipped),
      coalesced: counter(data.coalesced),
      budgetKbps,
      targetKbps: counter(data.br),
      lossPermille: counter(data.loss, 1000),
      captureUs: counter(data.capture_us),
      encodeUs: counter(data.encode_us),
      writeUs: counter(data.write_us),
    };
    return { kind: 'stats' as const, report, probe: data.probe === true };
  } catch {
    return;
  }
}
