import { execute, readyPlan } from './operations';
import { authenticatedSocket, openSocket, socketUrl, type SocketFactory } from '../browser/realtime';

type ScreenOperation = ['screens.signal' | 'screens.rfb', string];

export function ticketDestination([name, project]: ScreenOperation) {
  const plan = readyPlan([name, project], 'socket');
  if (plan.access !== 'server') throw new Error('invalid_transport');
  return socketUrl(plan.endpoint);
}

export function ticketSocket(operation: ScreenOperation, protocols: string[], factory: SocketFactory = openSocket) {
  return factory(ticketDestination(operation), protocols);
}

export function openHistory(project: string, signal: AbortSignal) {
  return execute(['history.changes', project], '', (plan, login) => {
    if (plan.transport !== 'socket' || plan.access !== 'cloud') throw new Error('invalid_transport');
    return authenticatedSocket(plan.endpoint, AbortSignal.any([signal, login]));
  });
}

export function openRelay(target: ['screens.personal' | 'folders.tunnel', string], device: {
  owner: string; proof: string;
}, signal: AbortSignal) {
  return execute(target, '', async (plan, login) => {
    if (plan.transport !== 'relay' || plan.access !== 'server') throw new Error('invalid_transport');
    const { socket } = await authenticatedSocket(plan.endpoint, AbortSignal.any([signal, login]), device);
    return socket;
  });
}
