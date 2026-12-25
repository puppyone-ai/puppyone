/* tslint:disable */
/* eslint-disable */

export class Port {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    write(data: Uint8Array): Promise<void>;
}

export class Session {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    open(files: boolean, output: Function): Promise<Port>;
    ping(): Promise<void>;
}

export class Tunnel {
    free(): void;
    [Symbol.dispose](): void;
    connect(folder: string, certificate: string, registered: string): Promise<Session>;
    constructor(send: Function);
    public_key(): string;
    receive(bytes: Uint8Array): Promise<void>;
}

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_port_free: (a: number, b: number) => void;
    readonly __wbg_session_free: (a: number, b: number) => void;
    readonly __wbg_tunnel_free: (a: number, b: number) => void;
    readonly port_write: (a: number, b: number, c: number) => number;
    readonly session_open: (a: number, b: number, c: number) => number;
    readonly session_ping: (a: number) => number;
    readonly tunnel_connect: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => number;
    readonly tunnel_new: (a: number, b: number) => void;
    readonly tunnel_public_key: (a: number, b: number) => void;
    readonly tunnel_receive: (a: number, b: number, c: number) => number;
    readonly ring_core_0_17_14__bn_mul_mont: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly __wasm_bindgen_func_elem_648: (a: number, b: number, c: number, d: number) => void;
    readonly __wasm_bindgen_func_elem_679: (a: number, b: number, c: number, d: number) => void;
    readonly __wbindgen_export: (a: number) => void;
    readonly __wbindgen_export2: (a: number, b: number) => void;
    readonly __wbindgen_export3: (a: number, b: number) => number;
    readonly __wbindgen_export4: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
    readonly __wbindgen_export5: (a: number, b: number, c: number) => void;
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
