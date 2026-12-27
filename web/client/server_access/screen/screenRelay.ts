/** Shared transport policy. Credentials always come from the admitted session. */
export const MAX_PENDING_ICE = 128;

export function relaysForScreen(servers: RTCIceServer[] = []): RTCIceServer[] {
  return servers.flatMap(({ urls, username, credential }) => {
    const relays = (Array.isArray(urls) ? urls : [urls])
      .filter(url => typeof url === 'string' && /^turns?:[^\s]+$/i.test(url));
    return relays.length ? [{ urls: relays, username, credential }] : [];
  });
}

export function screenPeerConfig(servers?: RTCIceServer[]): RTCConfiguration {
  const iceServers = relaysForScreen(servers);
  if (!iceServers.length) throw new Error('relay');
  return { iceServers, iceTransportPolicy: 'relay', bundlePolicy: 'max-bundle' };
}

/** A healthy stream starts with an IDR. Only request another one when the
 * first picture has not arrived. Browser RTCP still handles later loss. */
export function recoverFirstPicture(input: RTCDataChannel, hasPicture: () => boolean) {
  const timer = setTimeout(() => {
    if (hasPicture() || input.readyState !== 'open') return;
    try { input.send('{"t":"pli"}'); } catch { /* channel teardown owns recovery */ }
  }, 400);
  return () => clearTimeout(timer);
}
