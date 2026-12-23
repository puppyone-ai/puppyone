import { chatCore } from './core/chatCore';
import type { AgentTool } from './types';

export type ReplyPart = { text: string } | { tools: AgentTool[] };

/** Rust records UTF-8 byte offsets in the original reply, including a possible <think> prefix.
 * Walk code points once; a malformed offset never splits a surrogate pair. */
export function replyParts(raw: string, text: string, tools: AgentTool[]): ReplyPart[] {
  if (!tools.length) return text ? [{ text }] : [];
  if (!tools.some(t => t.text_offset)) return text ? [{ tools }, { text }] : [{ tools }];
  const parts: ReplyPart[] = [];
  const prefix = raw.length - text.length;
  const offset = (tool: AgentTool) => Number.isSafeInteger(tool.text_offset) ? Math.max(0, tool.text_offset!) : 0;
  const sorted = [...tools].sort((a, b) => offset(a) - offset(b));
  const offsets = Uint32Array.from(sorted, t => Math.min(0xffffffff, offset(t)));
  // A UTF-8 byte count is an upper bound on UTF-16 units. Avoid copying
  // a growing reply after the final tool, keeping a possible surrogate pair.
  const cuts = chatCore.toolCuts(raw.slice(0, offsets[offsets.length - 1] + 1), offsets);
  let start = 0;
  for (const [i, tool] of sorted.entries()) {
    const end = Math.max(0, cuts[i] - prefix);
    if (end > start) parts.push({ text: text.slice(start, end) });
    const prev = parts.at(-1);
    if (prev && 'tools' in prev) prev.tools.push(tool);
    else parts.push({ tools: [tool] });
    start = end;
  }
  if (start < text.length) parts.push({ text: text.slice(start) });
  return parts;
}
