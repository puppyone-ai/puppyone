import type { ProviderIconLookup } from '@/features/files/components/access-points';
import { useImportProviders } from '@/lib/hooks/useData';
import { resolveProviderIconUrl } from '@/lib/providerIcons';
import { useMemo } from 'react';

export function useProviderIcons() {
  const { specs: connectorSpecs } = useImportProviders();
  return useMemo<ProviderIconLookup>(() => {
    const icons: ProviderIconLookup = {};
    for (const spec of connectorSpecs) {
      icons[spec.provider] = {
        icon: spec.icon,
        iconUrl: resolveProviderIconUrl({
          provider: spec.provider,
          icon: spec.icon,
          iconUrl: spec.icon_url,
        }),
      };
    }
    return icons;
  }, [connectorSpecs]);
}
