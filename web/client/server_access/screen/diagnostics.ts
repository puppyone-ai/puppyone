/** Screen Access reports what the viewer displayed separately from what the Server encoded. */
export interface ScreenDiagnostics {
  transport: 'rfb' | 'webrtc';
  fps: number;
  rttMs: number | null;
  encoding: string;
  continuousUpdates: boolean;
  fenceSupported: boolean;
  sender?: SenderReport;
}

interface SenderReport {
  encoderFps: number;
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
export function senderReport(text: unknown): SenderReport | undefined {
  if (typeof text !== 'string' || text.length > 1024) return;
  try {
    const data = JSON.parse(text);
    if (data?.t !== 's') return;
    const encoderFps = counter(data.fps, 240);
    if (encoderFps === undefined) return;
    return {
      encoderFps,
      targetKbps: counter(data.br),
      lossPermille: counter(data.loss, 1000),
      captureUs: counter(data.capture_us),
      encodeUs: counter(data.encode_us),
      writeUs: counter(data.write_us),
    };
  } catch {
    return;
  }
}
