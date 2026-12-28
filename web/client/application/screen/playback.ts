import { loadedClient, type Client } from '../../bindings/runtime';
import { supportsWebRtc } from '../../server_access/screen/webrtcClient';
import type { ScreenSessionTicket } from '../../bindings/screenTicket';

export type ScreenRecovery = InstanceType<Client['ScreenRecovery']>;

/** The admitted operation has already loaded the portable client. No JS fallback. */
export function newRecovery() {
  const client = loadedClient();
  return client && new client.ScreenRecovery();
}

export function screenTransport(recovery: ScreenRecovery, ticket: ScreenSessionTicket) {
  // No single-use ticket, TURN credentials, or endpoint is needed to choose a protocol.
  const { protocol, ticket_protocol_prefix, transport, transports, signal_protocol } = ticket;
  const offer = JSON.stringify({ protocol, ticket_protocol_prefix, transport, transports, signal_protocol });
  return recovery.transport(offer, supportsWebRtc(ticket));
}
