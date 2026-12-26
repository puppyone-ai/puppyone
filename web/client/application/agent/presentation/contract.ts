import type { Client } from '@/client/bindings/runtime';

export type ChatCore = Pick<Client,
  'history_order' | 'history_state' | 'stream_plan' | 'tool_cuts'>;
