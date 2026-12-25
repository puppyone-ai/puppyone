export type ChatCore = Pick<typeof import('@/packages/chat-wasm/chat_core'),
  'history_order' | 'history_state' | 'stream_plan' | 'tool_cuts'>;
