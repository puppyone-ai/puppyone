import { useProjectMutations } from '@/lib/hooks/useDirectory';
import { useCallback, useMemo } from 'react';
import { useComputerDirectory } from '@/contexts/Deployment';
import type { useOrganization } from '@/contexts/OrganizationContext';
import type { ProjectInfo } from '@/client/application/projects/catalog';
import type { OrganizationInfo } from '@/client/application/projects/organizations';
import { useProjects } from '@/lib/hooks/useData';
import { useAdeI18n } from '../i18n';
import type { AdeCreatingMachine } from '../types';
import { authorizedComputers, buildMachineCatalog, type MachineRow } from './machineCatalog';
import type { MachinePoolSnapshot } from './machinePool';
import { overviewEnabled } from './overview';
import { usePersonalComputers } from './usePersonalComputers';

function useOrganizationProjects(org: OrganizationInfo | null, accountId: string | null) {
  const { upsertProjectCache } = useProjectMutations();
  const { projects, isLoading, error, refresh } = useProjects(org?.id ?? null, accountId);
  const visible = useMemo(
    () => org && accountId ? authorizedComputers(projects, [org]) : [],
    [accountId, org, projects],
  );
  // The response belongs to the original account and organization even if the
  // user switched while the computer was booting.
  const publishProject = useCallback((project: ProjectInfo) => {
    if (!accountId || !org || project.org_id !== org.id) return;
    void upsertProjectCache(org.id, project).catch(() => {});
  }, [accountId, org, upsertProjectCache]);

  return { projects: visible, publishProject, isLoading, error, refresh };
}

function useVisibleCatalog({
  projects, orgs, poolState, creation,
}: {
  projects: readonly ProjectInfo[];
  orgs: readonly OrganizationInfo[];
  poolState: MachinePoolSnapshot;
  creation: AdeCreatingMachine | null;
}) {
  const personalLabel = useAdeI18n().t('sb.personal');
  const { sessionsLoaded, sessionsLoading } = poolState;
  return useMemo(
    () => buildMachineCatalog({
      projects, orgs, personalLabel, sessionsLoaded, sessionsLoading, creation,
    }),
    [projects, orgs, personalLabel, sessionsLoaded, sessionsLoading, creation],
  );
}

// Bind both subscriptions to the same Application plan. An organization
// loading or failing has no bearing on a personal-only directory.
export function useComputerCatalog(
  userId: string | null, organization: ReturnType<typeof useOrganization>,
  poolState: MachinePoolSnapshot, creatingMachine: AdeCreatingMachine | null,
) {
  const { orgs, currentOrg, isLoading: orgsLoading, error: orgsError, refreshOrgs } = organization;
  const directory = useComputerDirectory(userId);
  const discoveryPending = directory.state === 'loading';
  const discoveryFailed = directory.state === 'unavailable';
  const {
    projects,
    isLoading: projectsLoading,
    error: projectsError,
    refresh: refreshProjectList,
    publishProject,
  } = useOrganizationProjects(currentOrg, directory.cloud);

  const { personalComputers, failed: personalComputersFailed, loading: personalLoading, refresh: refreshComputers } =
    usePersonalComputers(directory.personal);
  const { machines, machineRows: cloudRows } = useVisibleCatalog({
    projects, orgs, poolState, creation: creatingMachine,
  });
  // A deep link may already render the named project. Publish its switcher
  // separately, once the other source has rows (or confirms there are none).
  const waitingForIcons = !overviewEnabled && personalLoading && !personalComputers.length && !!machines.length && !creatingMachine;
  const machineRows = useMemo<MachineRow[]>(() => waitingForIcons ? [] : [
    ...personalComputers.map(computer => ({ kind: 'personal' as const, key: `device:${userId}:${computer.deviceId}:${computer.registrationId}`, computer })),
    ...cloudRows,
  ], [cloudRows, personalComputers, userId, waitingForIcons]);
  const cloudLoading = Boolean(directory.cloud && (projectsLoading || orgsLoading));
  const catalogSettled = !discoveryPending && !discoveryFailed && !cloudLoading;
  const refreshCloudPermissions = useCallback(async () => {
    if (!directory.cloud) return;
    if (orgsError) await refreshOrgs();
    else await refreshProjectList();
  }, [directory.cloud, refreshProjectList, orgsError, refreshOrgs]);
  const refreshMachines = useCallback(async () => {
    refreshComputers();
    await refreshCloudPermissions();
  }, [refreshComputers, refreshCloudPermissions]);

  return {
    machines, machineRows, projects, personalComputersFailed, personalLoading,
    discoveryFailed, catalogSettled, publishProject, refreshMachines, refreshCloudPermissions,
    loading: discoveryPending || cloudLoading || waitingForIcons,
    machinesError: directory.cloud ? orgsError ?? projectsError ?? null : null,
  };
}
