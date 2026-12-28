import { useAdeI18n } from '../i18n';

const widths = {
  chat: [36, 78, 91, 64, 41, 86, 73],
  preview: [42, 87, 92, 74, 60, 90, 68],
  screen: [100],
  controls: [18, 31],
};

export function PersonalSkeleton({ kind }: { kind: keyof typeof widths }) {
  const { t } = useAdeI18n();
  return <div className="po-server-skeleton" data-kind={kind}
    role="status" aria-busy="true" aria-label={t('device.loading')}>
    {widths[kind].map((width, index) => <span key={index} style={{ width: width + '%' }} />)}
  </div>;
}
