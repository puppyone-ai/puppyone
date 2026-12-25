import { LayoutGrid } from 'lucide-react';
import { useAdeRuntime } from '../store/adeRuntime';
import { useAdeI18n } from '../i18n';
import { usePersonal } from '../personal/navigation';

export function HomeNavTile({ kind }: { kind: 'grid' | 'rail' }) {
  const { t } = useAdeI18n();
  const { homeState, goHome } = useAdeRuntime();
  const { active, clear } = usePersonal();
  const isHome = !active && homeState.view === 'home';
  return (
    <button
      type="button"
      className="ade-computer-tile ade-computer-tile-home"
      data-kind={kind}
      data-home-nav="true"
      data-selected={isHome ? 'true' : 'false'}
      aria-current={isHome ? 'page' : undefined}
      title={t('home.title')}
      aria-label={t('home.title')}
      onClick={() => { if (goHome()) clear(); }}
    >
      <LayoutGrid size={15} strokeWidth={1.8} />
    </button>
  );
}
