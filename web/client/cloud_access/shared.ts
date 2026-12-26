import type { CloudTransport } from '@puppyone/cloud-core';
import { json } from '@/client/cloud_access/api';

export const webCloudTransport: CloudTransport = {
  request: (action, { body, query } = {}) =>
    json(action, body === undefined ? undefined : { body: JSON.stringify(body) }, query),
};
