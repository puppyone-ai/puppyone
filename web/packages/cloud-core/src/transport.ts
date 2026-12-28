import type { SharedOperation } from '../../client-wasm/operations';

/** Factories validate domain responses. Application decides where and how
 * to run the operation, including escaping, retries and authentication. */
export interface CloudTransport {
  request<T>(action: SharedOperation, options?: { body?: unknown; query?: string }): Promise<T>;
}
