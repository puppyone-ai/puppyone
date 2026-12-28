export interface ScreenSessionTicket {
  ticket: string;
  protocol: string;
  ticket_protocol_prefix: string;
  transport: string;
  expires_at: number;
  /** e.g. `["webrtc", "vnc"]` when the machine can stream WebRTC. */
  transports?: string[];
  /** `puppyone.screen.signal.v1` with `webrtc`. */
  signal_protocol?: string;
  ice_servers?: Array<{ urls: string | string[]; username?: string; credential?: string }>;
  region?: string | null;
}
