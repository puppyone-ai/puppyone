import { useEffect, useState } from "react";
import { useLocalization } from "@puppyone/localization";
import {
  LIVERY_FAMILIES,
  LiveryBanner,
  LiverySwatch,
  formatLiverySerial,
  memberAvatarColor,
  memberAvatarInitial,
  rerollLiverySeed,
  resolveLiveryAccent,
  resolveSpaceLivery,
  type LiveryFamily,
} from "../../cloud/livery";
import type { DesktopCloudOrgMember } from "../../../lib/cloudApi";
import "./space-livery-settings.css";

export function SpaceLiverySettings({
  organizationId,
  spaceName,
  liveryFamily,
  liverySeed,
  members,
  editable,
  disabled,
  onSave,
}: Readonly<{
  organizationId: string;
  spaceName: string;
  liveryFamily?: LiveryFamily | null;
  liverySeed?: number | null;
  members: readonly DesktopCloudOrgMember[];
  editable: boolean;
  disabled: boolean;
  onSave: (next: Readonly<{ livery_family: LiveryFamily; livery_seed: number }>) => Promise<void>;
}>) {
  const { t } = useLocalization();
  const initial = resolveSpaceLivery({ id: organizationId, liveryFamily, liverySeed });
  const [family, setFamily] = useState<LiveryFamily>(initial.family);
  const [seed, setSeed] = useState<number>(initial.seed);

  useEffect(() => {
    const resolved = resolveSpaceLivery({ id: organizationId, liveryFamily, liverySeed });
    setFamily(resolved.family);
    setSeed(resolved.seed);
  }, [liveryFamily, liverySeed, organizationId]);

  const apply = (nextFamily: LiveryFamily, nextSeed: number) => {
    if (!editable || disabled) return;
    setFamily(nextFamily);
    setSeed(nextSeed);
    void onSave({ livery_family: nextFamily, livery_seed: nextSeed });
  };

  const accent = resolveLiveryAccent(family, seed);
  const previewMembers = members.length > 0
    ? members.slice(0, 3).map((m, idx) => ({
        id: m.user_id,
        label: m.display_name || m.email || m.user_id,
        here: idx < 2,
        working: idx === 0,
      }))
    : [{ id: organizationId, label: spaceName || "S", here: true, working: true }];

  return (
    <div className="desktop-space-livery" data-space-livery-settings="">
      <div className="desktop-space-livery-row">
        <div className="desktop-space-livery-key">
          <strong>{t("settings.space.livery.title")}</strong>
          <small>{t("settings.space.livery.description")}</small>
        </div>
        <div className="desktop-space-livery-families" role="radiogroup" aria-label={t("settings.space.livery.title")}>
          {LIVERY_FAMILIES.map((item) => {
            const selected = item === family;
            return (
              <button
                key={item}
                type="button"
                role="radio"
                aria-checked={selected}
                className={`desktop-space-livery-family${selected ? " is-selected" : ""}`}
                data-livery-option={item}
                disabled={!editable || disabled}
                onClick={() => apply(item, seed)}
              >
                <span className="desktop-space-livery-thumb">
                  <LiverySwatch family={item} seed={seed} width={84} height={30} />
                </span>
                <span className="desktop-space-livery-family-name">
                  {t(`settings.space.livery.family.${item}`)}
                </span>
              </button>
            );
          })}
        </div>
      </div>

      <div className="desktop-space-livery-row">
        <div className="desktop-space-livery-key">
          <strong>{t("settings.space.livery.current")}</strong>
          <small>{t("settings.space.livery.currentHint")}</small>
        </div>
        <div className="desktop-space-livery-preview-col">
          <div
            className="desktop-space-livery-preview"
            style={{ "--po-livery-accent": accent } as React.CSSProperties}
          >
            <LiveryBanner
              family={family}
              seed={seed}
              members={previewMembers}
              previewMode
              animate={false}
            />
            <div className="desktop-space-livery-preview-bar">
              <span className="desktop-space-livery-preview-plate" data-livery-decal="start">
                <LiverySwatch family={family} seed={seed} width={16} height={16} />
                <span className="desktop-space-livery-preview-name">{spaceName}</span>
              </span>
              <span className="desktop-space-livery-preview-faces" data-livery-decal="end">
                {previewMembers.map((member) => (
                  <span
                    key={member.id}
                    className={`desktop-space-livery-preview-face${member.working ? " is-working" : ""}`}
                    style={{ background: memberAvatarColor(member.id) }}
                    aria-hidden="true"
                  >
                    {memberAvatarInitial(member.label)}
                  </span>
                ))}
              </span>
            </div>
          </div>
          <div className="desktop-space-livery-controls">
            {editable && (
              <button
                type="button"
                className="desktop-settings-action"
                data-space-livery-reroll=""
                disabled={disabled}
                onClick={() => apply(family, rerollLiverySeed(seed))}
              >
                {t("settings.space.livery.reroll")}
              </button>
            )}
            <span className="desktop-space-livery-serial" data-space-livery-serial="">
              {t(`settings.space.livery.family.${family}`)} {formatLiverySerial(seed)}
            </span>
          </div>
        </div>
      </div>
    </div>
  );
}
