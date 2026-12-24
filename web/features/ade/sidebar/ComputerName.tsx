import type { PersonalHost } from '../store/personalHosts';

const systemIcons = { darwin: 'os-apple', win32: 'os-win', linux: 'os-linux' };

/** Mirrors Desktop agent_sidebar/rail.rs. Hardware marks stay in the picker. */
export function ComputerName({ platform, name, onInspect }: {
  platform: PersonalHost['platform'];
  name: string;
  onInspect?: () => void;
}) {
  const content = <>
    <span className="ade-computer-system" aria-hidden="true"
      style={{ maskImage: `url(/icons/${systemIcons[platform]}.svg)` }} />
    <strong title={name}>{name}</strong>
  </>;
  return onInspect
    ? <button type="button" className="ade-chosen-header-name" onClick={onInspect}>{content}</button>
    : <div className="ade-chosen-header-name">{content}</div>;
}
