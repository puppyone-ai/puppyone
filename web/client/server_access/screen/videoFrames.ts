/**
 * Only count presented frames. During a switch the element can still have the
 * previous track's dimensions. Wait for the first new callback before painting.
 * Older browsers may repaint the same picture on every animation tick.
 */
export function observeVideoFrames(video: HTMLVideoElement, frame: () => void) {
  const byFrame = typeof video.requestVideoFrameCallback === 'function'
    && typeof video.cancelVideoFrameCallback === 'function';
  let previousTime: number | undefined;
  let stopped = false;
  let handle: number;
  const schedule = () => {
    handle = byFrame ? video.requestVideoFrameCallback(next) : requestAnimationFrame(next);
  };
  const next = () => {
    if (stopped) return;
    if (video.videoWidth > 0 && video.videoHeight > 0 && (byFrame || previousTime !== video.currentTime)) {
      previousTime = video.currentTime;
      frame();
    }
    if (!stopped) schedule();
  };
  schedule();
  return () => {
    if (stopped) return;
    stopped = true;
    if (byFrame) video.cancelVideoFrameCallback(handle);
    else cancelAnimationFrame(handle);
  };
}
