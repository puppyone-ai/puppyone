import type { createRequestScope } from './requestScope';

/** The login and deadline cover the entire body, even while the consumer
 * pauses with unread events queued. There is only one owner of reader.cancel. */
export function scopedResponseBody(body: ReadableStream<Uint8Array>, scope: ReturnType<typeof createRequestScope>) {
  const reader = body.getReader();
  let finished = false;
  let onAbort: () => void;
  function finish() {
    finished = true;
    scope.signal.removeEventListener('abort', onAbort);
    scope.dispose();
  }
  async function stop(reason: unknown) {
    if (finished) return;
    finish();
    scope.abort(reason);
    try { await reader.cancel(reason); } finally { reader.releaseLock(); }
  }
  return new ReadableStream<Uint8Array>({
    start(controller) {
      onAbort = () => {
        controller.error(scope.signal.reason);
        void stop(scope.signal.reason).catch(() => {});
      };
      if (scope.signal.aborted) onAbort();
      else scope.signal.addEventListener('abort', onAbort, { once: true });
    },
    async pull(controller) {
      try {
        const { done, value } = await reader.read();
        if (finished) return;
        if (done) {
          finish();
          reader.releaseLock();
          controller.close();
        } else controller.enqueue(value);
      } catch (error) {
        if (finished) return;
        controller.error(error);
        await stop(error).catch(() => {});
      }
    },
    cancel: stop,
  });
}
