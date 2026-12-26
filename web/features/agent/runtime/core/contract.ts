export type ChatCore = Pick<typeof import('@/packages/client-wasm/client_core'),
  'history_order' | 'history_state' | 'stream_plan' | 'tool_cuts'>;
