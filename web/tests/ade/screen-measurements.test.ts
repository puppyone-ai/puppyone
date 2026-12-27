import { afterEach, describe, expect, it, vi } from 'vitest';
import { observeVideoFrames } from '@/client/server_access/screen/videoFrames';
import { ScreenMeasurements } from '@/client/server_access/screen/measurements';

function setup(enabled = true, onPreviewPause?: () => void) {
  vi.useFakeTimers();
  const dc = { readyState: 'open', bufferedAmount: 0, send: vi.fn(), onmessage: null as ((e: { data: string }) => void) | null };
  const video = {
    videoWidth: 1920, videoHeight: 1246, currentTime: 0,
    ownerDocument: { defaultView: { devicePixelRatio: 2 } },
    getBoundingClientRect: vi.fn(() => ({ width: 960, height: 960 })),
    requestVideoFrameCallback: vi.fn((_callback: () => void) => 17), cancelVideoFrameCallback: vi.fn(),
  };
  const peer = { getStats: vi.fn(async (): Promise<unknown> => new Map()) };
  const sink = vi.fn();
  const measurements = new ScreenMeasurements(peer as unknown as RTCPeerConnection, dc as unknown as RTCDataChannel,
    video as unknown as HTMLVideoElement, enabled ? sink : undefined, onPreviewPause);
  const send = (data: object) => dc.onmessage?.({ data: JSON.stringify(data) });
  return { measurements, send, peer, dc, video, sink };
}

const report = { t: 's', br: 4000, w: 1920, h: 1246, fps: 22, fps_limit: 30, skipped: 3, probe: true };
describe('screen measurements shared by Cloud and personal displays', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    sessionStorage.removeItem('puppyone.screen.diagnostics');
  });

  it('keeps cumulative video bytes without decoder timing and ignores invalid reports', async () => {
    const { measurements, peer, sink } = setup();
    measurements.frame();
    for (const bytesReceived of [0, 5_000_000_123, undefined, -1, 0.5, Number.MAX_SAFE_INTEGER + 1]) {
      peer.getStats.mockResolvedValueOnce([{ type: 'inbound-rtp', kind: 'video', bytesReceived }]);
      await vi.advanceTimersByTimeAsync(1000);
      const view = sink.mock.calls.at(-1)?.[0];
      const expected = bytesReceived === 0 || bytesReceived === 5_000_000_123 ? bytesReceived : undefined;
      expect(view.videoPayloadBytes).toBe(expected);
      expect(view.receivedKbps).toBeUndefined();
    }
    measurements.close();
  });

  it('separates channel timing, ICE, decoder counters and actual video frames', async () => {
    const { measurements, send, peer, dc, sink } = setup();
    let step = 0;
    peer.getStats.mockImplementation(async () => [
      { type: 'candidate-pair', state: 'succeeded', nominated: true, currentRoundTripTime: 0.025 },
      { type: 'inbound-rtp', kind: 'video', timestamp: ++step * 1000,
        framesDecoded: step * 20, totalDecodeTime: step * 0.1, bytesReceived: step * 300_000,
        freezeCount: 2, totalFreezesDuration: 0.793 },
    ]);
    await vi.advanceTimersByTimeAsync(350);
    measurements.frame();
    send(report);
    send({ ...report, budget_kbps: 1870, coalesced: 7 });
    expect(dc.send).toHaveBeenCalledTimes(1);
    expect(JSON.parse(dc.send.mock.calls[0][0])).toEqual({ t: 'ping', n: 1 });
    send({ t: 'pong', n: 2 });
    await vi.advanceTimersByTimeAsync(30);
    send({ t: 'pong', n: 1 });
    await vi.advanceTimersByTimeAsync(970);
    measurements.frame();
    await vi.advanceTimersByTimeAsync(1000);
    expect(sink).toHaveBeenLastCalledWith(expect.objectContaining({
      firstFrameMs: 350, maxPaintGapMs: 1000, freezeCount: 2, totalFreezesMs: 793, inputRttMs: 30, rttMs: 25, fps: 1, decodedFps: 20, decodeUs: 5000,
      receivedKbps: 2400, videoPayloadBytes: 600_000, videoWidth: 1920, videoHeight: 1246,
      sender: expect.objectContaining({ budgetKbps: 1870, coalesced: 7, encoderFps: 22, fpsLimit: 30, width: 1920, height: 1246, skipped: 3 }),
    }));
    await vi.advanceTimersByTimeAsync(2000);
    expect(sink.mock.calls.at(-1)?.[0].sender).toBeUndefined();
    expect(sink.mock.calls.at(-1)?.[0].inputRttMs).toBeUndefined();
    measurements.close();
  });

  it('keeps a silent preview pending only on explicit pauses without polling or reporting a frame', async () => {
    const pause = vi.fn();
    const { measurements, send, dc, peer } = setup(false, pause);
    send(report);
    send({ ...report, budget_kbps: 0 });
    send({ ...report, budget_kbps: '0', br: 0, fps_limit: 0 });
    expect(pause).not.toHaveBeenCalled();
    send({ ...report, budget_kbps: 0, br: 0, fps_limit: 0 });
    await vi.advanceTimersByTimeAsync(2000);
    expect(pause).toHaveBeenCalledOnce();
    expect(dc.send).not.toHaveBeenCalled();
    expect(peer.getStats).not.toHaveBeenCalled();
    measurements.close();
    expect(dc.onmessage).toBeNull();
  });

  it('does not probe older peers or queue behind real input', () => {
    const { measurements, send, dc } = setup();
    send({ ...report, probe: false });
    send({ ...report, fps: -1 });
    send({ ...report, secret: 'x'.repeat(1024) });
    dc.bufferedAmount = 4096;
    send(report);
    expect(dc.send).not.toHaveBeenCalled();
    measurements.close();
    expect(dc.onmessage).toBeNull();
  });

  it('does not poll an unobserved personal preview, or log any raw peer details when enabled', async () => {
    const off = setup(false);
    off.measurements.observeVideo();
    expect(off.dc.onmessage).toBeNull();
    expect(off.video.getBoundingClientRect).not.toHaveBeenCalled();
    expect(off.video.requestVideoFrameCallback).not.toHaveBeenCalled();
    off.measurements.close();
    sessionStorage.setItem('puppyone.screen.diagnostics', '1');
    const info = vi.spyOn(console, 'info').mockImplementation(() => {});
    const active = setup(false);
    active.measurements.observeVideo();
    await vi.advanceTimersByTimeAsync(1100);
    expect(info).not.toHaveBeenCalled();
    const callback = () => active.video.requestVideoFrameCallback.mock.calls.at(-1)![0]();
    callback();
    callback(); // New frame callbacks can have the same rounded currentTime.
    active.send({ ...report, credentials: 'sensitive' });
    await vi.advanceTimersByTimeAsync(1000);
    expect(info).toHaveBeenCalledWith('screen.webrtc.sample', expect.any(String));
    const sample = () => JSON.parse(info.mock.calls.at(-1)![1]);
    const first = sample();
    expect(first).toMatchObject({
      stream: expect.any(Number), fps: 2, firstFrameMs: 1100, paintWidth: 1920, paintHeight: 1246,
    });
    active.video.getBoundingClientRect.mockReturnValue({ width: 0, height: 0 });
    await vi.advanceTimersByTimeAsync(1000);
    expect(sample().paintWidth).toBeUndefined();
    expect(sample().stream).toBe(first.stream);
    expect(JSON.stringify(info.mock.calls)).not.toContain('sensitive');
    active.measurements.close();
    expect(active.video.cancelVideoFrameCallback).toHaveBeenCalledWith(17);
    const reopened = setup(false);
    reopened.measurements.frame();
    await vi.advanceTimersByTimeAsync(1000);
    expect(sample().stream).not.toBe(first.stream);
    reopened.measurements.close();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('deduplicates animation ticks in older browsers and stops inside a callback', async () => {
    vi.useFakeTimers();
    const video = { videoWidth: 640, videoHeight: 480, currentTime: 1 } as HTMLVideoElement;
    const frame = vi.fn();
    const stop = observeVideoFrames(video, frame);
    await vi.advanceTimersByTimeAsync(60);
    expect(frame).toHaveBeenCalledTimes(1);
    frame.mockImplementationOnce(stop);
    video.currentTime = 2;
    await vi.advanceTimersByTimeAsync(60);
    expect(frame).toHaveBeenCalledTimes(2);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('drops an outstanding browser sample on close and resets on the next display', async () => {
    const { measurements, send, peer, sink } = setup();
    let finish!: () => void;
    peer.getStats.mockImplementation(() => new Promise<unknown>(resolve => { finish = () => resolve(new Map()); }));
    measurements.frame();
    send(report);
    await vi.advanceTimersByTimeAsync(1200);
    measurements.close();
    finish();
    await Promise.resolve();
    expect(sink).not.toHaveBeenCalled();
    const next = setup();
    next.measurements.frame();
    await vi.advanceTimersByTimeAsync(1000);
    expect(next.sink.mock.calls[0][0].sender).toBeUndefined();
    next.measurements.close();
  });
});
