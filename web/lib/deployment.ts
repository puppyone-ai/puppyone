/** Public configuration, never identity, authorization or a runtime health check. */
export type DeploymentCapabilities = {
  personalComputers: boolean;
  cloudComputers: boolean;
  cloudScreen: boolean;
  isolatedAgents: boolean;
  screenRelay: boolean;
  billing: boolean;
  inference: 'native' | 'managed' | 'operator';
};

export const limitedDeployment: DeploymentCapabilities = {
  personalComputers: false, cloudComputers: false, cloudScreen: false,
  isolatedAgents: false, screenRelay: false, billing: false, inference: 'native',
};

function validInference(value: unknown): value is DeploymentCapabilities['inference'] {
  return value === 'native' || value === 'managed' || value === 'operator';
}

// Existing schema-1 deployments predate per-compute features.
export function readDeployment(document: unknown): DeploymentCapabilities | null {
  if (!document || typeof document !== 'object' || !('schemaVersion' in document)
      || document.schemaVersion !== 1 || !('capabilities' in document)) return null;
  const flags = document.capabilities;
  if (!flags || typeof flags !== 'object') return null;
  const { personalComputers, cloudComputers, cloudScreen = true, isolatedAgents = true,
    screenRelay, billing, inference } = flags as Partial<DeploymentCapabilities>;
  if (typeof personalComputers !== 'boolean' || typeof cloudComputers !== 'boolean'
      || typeof cloudScreen !== 'boolean' || typeof isolatedAgents !== 'boolean'
      || typeof screenRelay !== 'boolean' || typeof billing !== 'boolean'
      || !validInference(inference)) return null;
  return { personalComputers, cloudComputers, screenRelay, billing, inference,
    cloudScreen: cloudComputers && cloudScreen, isolatedAgents: cloudComputers && isolatedAgents };
}
