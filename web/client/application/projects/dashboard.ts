import { createResourceDashboardApi } from '@puppyone/cloud-core';
import { webCloudTransport } from '@/client/cloud_access/shared';
export const { getResourceDashboard } = createResourceDashboardApi(webCloudTransport);
