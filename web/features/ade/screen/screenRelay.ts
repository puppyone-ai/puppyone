/** Shared transport policy. Credentials always come from the admitted session. */
export function screenPeerConfig(servers?: RTCIceServer[]): RTCConfiguration {
  const iceServers = (servers ?? []).flatMap(({ urls, username, credential }) => {
    const relays = (Array.isArray(urls) ? urls : [urls]).filter(url => /^turns?:/i.test(url));
    return relays.length ? [{ urls: relays, username, credential }] : [];
  });
  if (!iceServers.length) throw new Error('relay');
  return { iceServers, iceTransportPolicy: 'relay', bundlePolicy: 'max-bundle' };
}
