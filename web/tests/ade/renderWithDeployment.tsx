import { type ReactElement, type ReactNode } from 'react';
import { render as mount } from '@testing-library/react';
import { DeploymentProvider } from '@/contexts/Deployment';
import type { DeploymentSnapshot } from '@/lib/deployment';

// Shell tests mount below the Next root. Supply the deployment they intend
// to exercise explicitly instead of granting features to every orphan view.
const deployed: DeploymentSnapshot = {
  schemaVersion: 1, source: 'published', directories: 'both', refreshAfterMs: 300_000,
  capabilities: {
    cloudComputers: true, personalComputers: true, cloudScreen: true, isolatedAgents: true,
    billing: true, inference: 'managed', screenRelay: true,
  },
};

function ShellDeployment({ children }: { children: ReactNode }) {
  return <DeploymentProvider initial={deployed}>{children}</DeploymentProvider>;
}

export function render(ui: ReactElement) {
  return mount(ui, { wrapper: ShellDeployment });
}
