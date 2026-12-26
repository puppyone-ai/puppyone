import { getServerDeployment } from '@/lib/server-deployment';

export async function GET() {
  const capabilities = await getServerDeployment();
  return Response.json({ schemaVersion: 1, capabilities }, {
    status: capabilities ? 200 : 503, headers: { 'Cache-Control': 'no-store' },
  });
}
