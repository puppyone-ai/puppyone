import { getServerDeployment } from '@/lib/server-deployment';

export async function GET() {
  const snapshot = await getServerDeployment('refresh');
  return Response.json(snapshot ?? { schemaVersion: 1, capabilities: null }, {
    status: snapshot ? 200 : 503, headers: { 'Cache-Control': 'no-store' },
  });
}
