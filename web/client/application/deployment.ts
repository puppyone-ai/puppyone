import { readDeployment } from '@/lib/deployment';
import { publicData } from '../bindings/api';

export async function refreshDeployment() {
  const next = readDeployment(await publicData(['deployment.read']));
  if (!next) throw new Error('Deployment configuration unavailable');
  return next;
}
