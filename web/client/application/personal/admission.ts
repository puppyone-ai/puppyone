import { relayProof, type Caller } from '../../cloud_access/computerIdentity';
import { openRelay } from '../../bindings/realtime';

export async function openServerRelay(caller: Caller, kind: 'screen' | 'tunnel', target: string, signal: AbortSignal) {
  signal.throwIfAborted();
  const device = await relayProof(caller, kind, target);
  const operation = kind === 'screen' ? 'screens.personal' : 'folders.tunnel';
  return openRelay([operation, target], device, AbortSignal.any([signal, device.login]));
}
