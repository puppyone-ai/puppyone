/* tslint:disable */
/* eslint-disable */

/**
 * Codes are part of the web adapter ABI. A gap invalidates predictions for
 * the rest of this batch until the caller obtains a validated Host snapshot.
 */
export enum FrameAction {
    Skip = 0,
    Text = 1,
    Reset = 2,
    Snapshot = 3,
}

export function history_order(sequences: Float64Array): Uint32Array;

export function history_state(raw: string): string | undefined;

/**
 * Only cursors and frame kinds cross the boundary, never the full transcript.
 * IDs are exact JS safe integers, including values larger than u32::MAX.
 */
export function stream_plan(cursor: number, ids: Float64Array, kinds: Uint8Array): Uint8Array;

/**
 * Given sorted UTF-8 byte offsets, walk the reply once and emit JS indices.
 */
export function tool_cuts(raw: string, offsets: Uint32Array): Uint32Array;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly history_order: (a: number, b: number, c: number) => void;
    readonly history_state: (a: number, b: number, c: number) => void;
    readonly stream_plan: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly tool_cuts: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
    readonly __wbindgen_export: (a: number, b: number) => number;
    readonly __wbindgen_export2: (a: number, b: number, c: number) => void;
    readonly __wbindgen_export3: (a: number, b: number, c: number, d: number) => number;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
