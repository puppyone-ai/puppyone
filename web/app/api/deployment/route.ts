import { getServerDeployment } from '@/lib/server-deployment';

export async function GET() {
  const snapshot = await getServerDeployment('refresh');
  const headers = { 'Cache-Control': 'no-store' };
  if (!snapshot) return Response.json({ schemaVersion: 1, capabilities: null }, { status: 503, headers });
  return Response.json(snapshot, { status: snapshot.source === 'denied' ? 403 : 200, headers });
}
