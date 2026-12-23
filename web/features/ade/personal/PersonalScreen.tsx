import { useEffect, useRef, useState } from 'react';
import { useAdeI18n, type AdeMessageKey } from '../i18n';
import { type Caller, hostSocket } from './identity';

type Signal =
  | { type: 'displays'; ticket: string; displays: { id: string }[] }
  | { type: 'session'; ice_servers: RTCIceServer[] }
  | { type: 'answer'; sdp: string }
  | { type: 'ice'; candidate: string; sdp_mid?: string; sdp_mline_index?: number }
  | { type: 'error'; code: string };

function viewer(ws: WebSocket, video: HTMLVideoElement, signal: AbortSignal, display: string) {
  let peer: RTCPeerConnection | undefined;
  const pending: RTCIceCandidateInit[] = [];
  const send = (data: object) => {
    if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(data));
  };
  signal.addEventListener('abort', () => {
    peer?.close();
    video.srcObject = null;
  });
  return async (message: Signal) => {
    if (signal.aborted) return;
    if (message.type === 'error') throw new Error(message.code);
    if (message.type === 'displays') {
      const id = message.displays.find(item => item.id === display)?.id ?? message.displays[0].id;
      send({ type: 'select', ticket: message.ticket, display: id, control: false });
      return message.displays;
    }
    if (message.type === 'session' && !peer) {
      const pc = peer = new RTCPeerConnection({ iceServers: message.ice_servers, iceTransportPolicy: 'relay' });
      pc.addTransceiver('video', { direction: 'recvonly' });
      const input = pc.createDataChannel('input');
      input.onopen = () => input.send(JSON.stringify({ t: 'pli' }));
      pc.ontrack = event => { if (!signal.aborted) video.srcObject = new MediaStream([event.track]); };
      pc.onconnectionstatechange = () => { if (pc.connectionState === 'failed') ws.close(); };
      pc.onicecandidate = ({ candidate }) => {
        if (candidate?.type === 'relay') send({
          type: 'ice', candidate: candidate.candidate,
          sdp_mid: candidate.sdpMid, sdp_mline_index: candidate.sdpMLineIndex,
        });
      };
      const offer = await pc.createOffer();
      await pc.setLocalDescription(offer);
      send({ type: 'offer', sdp: offer.sdp });
    } else if (message.type === 'answer' && peer) {
      await peer.setRemoteDescription({ type: 'answer', sdp: message.sdp });
      for (const candidate of pending.splice(0)) await peer.addIceCandidate(candidate);
    } else if (message.type === 'ice' && peer && message.candidate) {
      const ice = { candidate: message.candidate, sdpMid: message.sdp_mid, sdpMLineIndex: message.sdp_mline_index };
      if (peer.remoteDescription) await peer.addIceCandidate(ice);
      else pending.push(ice);
    }
  };
}

export function PersonalScreen({ caller, registration }: { caller: Caller; registration: string }) {
  const { t } = useAdeI18n();
  const video = useRef<HTMLVideoElement>(null);
  const [display, choose] = useState('');
  const [displays, list] = useState<{ id: string }[]>([]);
  const [status, setStatus] = useState<AdeMessageKey | null>('device.connecting');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const stop = (error?: Error) => {
      if (signal.aborted) return;
      setStatus(error?.message === 'desktop_plan_required' ? 'device.paid' : 'device.screenError');
      controller.abort();
    };
    const timer = setTimeout(stop, 30000);
    const element = video.current!;
    setStatus('device.connecting');
    element.onplaying = () => { clearTimeout(timer); setStatus(null); };
    void hostSocket(caller, 'screen', registration, signal).then(ws => {
      const accept = viewer(ws, element, signal, display);
      ws.onclose = () => stop();
      let queue = Promise.resolve();
      ws.onmessage = event => {
        queue = queue.then(async () => {
          const options = await accept(JSON.parse(event.data));
          if (!signal.aborted && options) list(options);
        }).catch(stop);
      };
    }).catch(stop);
    return () => { clearTimeout(timer); element.onplaying = null; controller.abort(); };
  }, [caller, registration, display, attempt]);
  return <main className="personal-video">
    <div className="ade-drawer-subbar">
      <small>{t('device.viewOnly')}</small>
      {displays.length > 1 && <select aria-label={t('device.display')} value={display || displays[0].id}
        onChange={event => choose(event.target.value)}>
        {displays.map(({ id }, index) => <option key={id} value={id}>{t('device.display')} {index + 1}</option>)}
      </select>}
    </div>
    {status && <div role="status" className="personal-center">
      {t(status)}
      {status !== 'device.connecting' && <button className="ade-inline-link" onClick={() => retry(n => n + 1)}>{t('device.again')}</button>}
    </div>}
    <video ref={video} muted playsInline autoPlay hidden={!!status} />
  </main>;
}
