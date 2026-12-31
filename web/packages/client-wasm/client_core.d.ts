/* tslint:disable */
/* eslint-disable */

export class ComputerList {
    free(): void;
    [Symbol.dispose](): void;
    begin(): bigint | undefined;
    cancel(): void;
    failed(ticket: bigint, status: number, reason: string): boolean;
    constructor();
    /**
     * Reject responses from superseded/aborted effects. If the catalog is
     * malformed, fail closed and retain display-only metadata on an outage.
     */
    receive(ticket: bigint, payload: string): boolean;
    reset(): void;
    retired(): boolean;
    retryable(): boolean;
    rows(): string;
}

export class DisplaySelection {
    free(): void;
    [Symbol.dispose](): void;
    confirm_session(receipt: string): string;
    constructor(hello: string, display: string | null | undefined, control: boolean, preview: boolean);
    readonly control: boolean;
    readonly display: string;
    readonly limit: number;
}

/**
 * Codes are part of the web adapter ABI. A gap invalidates predictions for
 * the rest of this batch until the caller obtains a validated Server snapshot.
 */
export enum FrameAction {
    Skip = 0,
    Text = 1,
    Reset = 2,
    Snapshot = 3,
}

/**
 * Retain only the last transport decision between calls. Credentials stay in
 * the browser adapter, and every new attempt must request its own admission.
 */
export class ScreenRecovery {
    free(): void;
    [Symbol.dispose](): void;
    after_loss(presented: boolean): number | undefined;
    constructor();
    transport(offer: string, webrtc_ready: boolean): string;
}

export function billing_overview(org: string, summary: string, usage: string, catalog: string): string | undefined;

export function billing_owner(user: string, org: string, raw: string): boolean;

export function deployment_retry_after_ms(failures: number): number;

export function discover_deployment(base: string, status: number, raw: string): string | undefined;

/**
 * A zero delay means the user must explicitly try again.
 */
export function display_retry_delay_ms(pinned: boolean, attempt: number): number;

export function history_order(sequences: Float64Array): Uint32Array;

export function history_state(raw: string): string | undefined;

/**
 * Only typed user actions cross the boundary. File paths, the owning chat,
 * and the SSH subsystem all come from the common application contract.
 */
export function personal_action(intent: string): string;

/**
 * Receives an operation name and data, never an origin, protocol, or verb.
 */
export function plan_operation(name: string, args: string, query: string): string;

export function read_deployment_snapshot(previous: string, status: number, raw: string): string | undefined;

/**
 * A validated inventory can be shown for reselection after a hot unplug,
 * even if the specifically pinned display has disappeared.
 */
export function screen_inventory(hello: string): string;

/**
 * Only cursors and frame kinds cross the boundary, never the full transcript.
 * IDs are exact JS safe integers, including values larger than u32::MAX.
 */
export function stream_plan(cursor: number, ids: Float64Array, kinds: Uint8Array): Uint8Array;

/**
 * Given sorted UTF-8 byte offsets, walk the reply once and emit JS indices.
 */
export function tool_cuts(raw: string, offsets: Uint32Array): Uint32Array;

export function transient_inventory_failure(status: number): boolean;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_computerlist_free: (a: number, b: number) => void;
    readonly __wbg_displayselection_free: (a: number, b: number) => void;
    readonly __wbg_screenrecovery_free: (a: number, b: number) => void;
    readonly billing_overview: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number) => void;
    readonly billing_owner: (a: number, b: number, c: number, d: number, e: number, f: number) => number;
    readonly computerlist_begin: (a: number, b: number) => void;
    readonly computerlist_cancel: (a: number) => void;
    readonly computerlist_failed: (a: number, b: number, c: bigint, d: number, e: number, f: number) => void;
    readonly computerlist_new: () => number;
    readonly computerlist_receive: (a: number, b: number, c: bigint, d: number, e: number) => void;
    readonly computerlist_reset: (a: number) => void;
    readonly computerlist_retired: (a: number) => number;
    readonly computerlist_retryable: (a: number) => number;
    readonly computerlist_rows: (a: number, b: number) => void;
    readonly deployment_retry_after_ms: (a: number) => number;
    readonly discover_deployment: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly display_retry_delay_ms: (a: number, b: number) => number;
    readonly displayselection_confirm_session: (a: number, b: number, c: number, d: number) => void;
    readonly displayselection_control: (a: number) => number;
    readonly displayselection_display: (a: number, b: number) => void;
    readonly displayselection_limit: (a: number) => number;
    readonly displayselection_new: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly history_order: (a: number, b: number, c: number) => void;
    readonly history_state: (a: number, b: number, c: number) => void;
    readonly personal_action: (a: number, b: number, c: number) => void;
    readonly plan_operation: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly read_deployment_snapshot: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly screen_inventory: (a: number, b: number, c: number) => void;
    readonly screenrecovery_after_loss: (a: number, b: number) => number;
    readonly screenrecovery_new: () => number;
    readonly screenrecovery_transport: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly stream_plan: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly tool_cuts: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly transient_inventory_failure: (a: number) => number;
    readonly __wbindgen_export: (a: number) => void;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
    readonly __wbindgen_export2: (a: number, b: number) => number;
    readonly __wbindgen_export3: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_export4: (a: number, b: number, c: number) => void;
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
