import { raw as sendRaw } from './api';
import type { ScreenSessionTicket } from '../application/screen/ticket';

export async function requestScreenSession(projectId: string, signal?: AbortSignal): Promise<ScreenSessionTicket> {
  return sendRaw<ScreenSessionTicket>(
    ['screens.admit', projectId],
    {
      signal,
      timeoutMs: 90_000,
    },
  );
}
