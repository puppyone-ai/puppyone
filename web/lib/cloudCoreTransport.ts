import type { CloudTransport } from '@puppyone/cloud-core';
import { json } from '@/client/bindings/api';

export const webCloudTransport: CloudTransport = {
  request: (action, { body, query } = {}) =>
    json(action, body === undefined ? undefined : { body: JSON.stringify(body) }, query),
};
