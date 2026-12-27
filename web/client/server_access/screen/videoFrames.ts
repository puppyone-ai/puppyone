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

/** Install after attaching this peer's track. An old video's dimensions or
 * readyState alone must never enable control or suppress a recovery request. */
export function waitForPicture(video: HTMLVideoElement, stream: MediaStream, signal: AbortSignal, ready: () => void) {
  let stop: () => void;
  const cancel = () => {
    stop();
    signal.removeEventListener('abort', cancel);
  };
  const frame = () => {
    if (signal.aborted || video.srcObject !== stream || !video.videoWidth || !video.videoHeight) return;
    cancel();
    ready();
  };
  if (typeof video.requestVideoFrameCallback === 'function' && typeof video.cancelVideoFrameCallback === 'function') {
    stop = observeVideoFrames(video, frame);
  } else {
    // A playing event on the newly attached stream is stronger than a
    // requestAnimationFrame tick with the previous stream's dimensions.
    video.addEventListener('playing', frame);
    stop = () => video.removeEventListener('playing', frame);
  }
  signal.addEventListener('abort', cancel, { once: true });
}
