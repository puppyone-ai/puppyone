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

// While discovery is pending, keep optional controls hidden. Directory loading
// uses the snapshot state, never these placeholder values.
export const limitedDeployment: DeploymentCapabilities = {
  personalComputers: false, cloudComputers: false, cloudScreen: false,
  isolatedAgents: false, screenRelay: false, billing: false, inference: 'native',
};

/** Public projection emitted by the same Rust module in Next and the browser. */
export type DeploymentSnapshot = {
  schemaVersion: 1;
  source: 'published' | 'legacy' | 'denied';
  refreshAfterMs: number;
  capabilities: DeploymentCapabilities;
  directories: 'both' | 'cloud' | 'personal' | 'disabled';
};
