import { useEffect, useRef, useState } from "react";
import { disableTooltipHints } from "@puppyone/shared-ui";
import { useLocalization } from "@puppyone/localization";
import { DesktopOverlayLayer } from "../components/DesktopOverlayPortal";
import { useAnchoredOverlayPosition } from "../components/useAnchoredOverlayPosition";
import { AgentEntryIcon } from "../components/brand/AgentEntryIcon";
import { memberAvatarColor, memberAvatarInitial } from "../features/cloud/livery";
import type { CloudWorkspaceMember } from "../features/cloud/workbench/useCloudWorkspacePresence";
import "./cloud-workspace-members.css";

const VISIBLE_MEMBER_LIMIT = 3;
const POPOVER_WIDTH = 280;
const HIDE_DELAY_MS = 120;

/**
 * Collaborating Space members currently on this Cloud Computer, rendered as
 * circular avatars on a livery decal pill. Separate from external connected Agents.
 */
export function CloudWorkspaceMemberPeople({
  members,
  spaceName,
}: Readonly<{
  members: readonly CloudWorkspaceMember[];
  spaceName?: string | null;
}>) {
  const { t } = useLocalization();
  const [open, setOpen] = useState(false);
  const [failedImages, setFailedImages] = useState<ReadonlySet<string>>(() => new Set());
  const anchorRef = useRef<HTMLButtonElement>(null);
  const hideTimer = useRef<number | null>(null);

  const cancelHide = () => {
    if (hideTimer.current !== null) {
      window.clearTimeout(hideTimer.current);
      hideTimer.current = null;
    }
  };
  useEffect(() => cancelHide, []);

  const here = members.filter((m) => m.here);
  const awayCount = Math.max(0, members.length - here.length);
  const displayed = here.length > 0 ? here : members.slice(0, 1);
  if (displayed.length === 0) return null;

  const shown = displayed.slice(0, VISIBLE_MEMBER_LIMIT);
  const overflow = displayed.length - shown.length;

  const scheduleHide = () => {
    cancelHide();
    hideTimer.current = window.setTimeout(() => setOpen(false), HIDE_DELAY_MS);
  };

  const handleImageError = (url: string) => {
    setFailedImages((prev) => {
      if (prev.has(url)) return prev;
      const next = new Set(prev);
      next.add(url);
      return next;
    });
  };

  const title = spaceName
    ? t("cloud.livery.members.onSpaceNow", { space: spaceName })
    : t("cloud.livery.members.hereNow");

  return (
    <div
      className="desktop-titlebar-cloud-members-wrap"
      data-window-no-drag="true"
      ref={(el) => { if (el) disableTooltipHints(el); }}
      onPointerEnter={() => { cancelHide(); setOpen(true); }}
      onPointerLeave={scheduleHide}
    >
      <button
        ref={anchorRef}
        type="button"
        className="desktop-titlebar-cloud-members"
        data-cloud-workspace-members=""
        aria-label={title}
        aria-expanded={open}
        aria-haspopup="dialog"
        onClick={() => setOpen((value) => !value)}
        onBlur={(event) => {
          if (!event.currentTarget.parentElement?.contains(event.relatedTarget as Node | null)) {
            setOpen(false);
          }
        }}
      >
        {shown.map((member) => (
          <MemberFace
            key={member.userId}
            member={member}
            failedImages={failedImages}
            onImageError={handleImageError}
          />
        ))}
        {overflow > 0 && (
          <span className="po-member-face po-member-face-more" aria-hidden="true">
            +{overflow}
          </span>
        )}
      </button>
      {open && anchorRef.current && (
        <CloudWorkspaceMembersCard
          anchorRef={anchorRef}
          title={title}
          members={displayed}
          awayCount={awayCount}
          failedImages={failedImages}
          onImageError={handleImageError}
          onPointerEnter={cancelHide}
          onPointerLeave={scheduleHide}
        />
      )}
    </div>
  );
}

function MemberFace({
  member,
  size = "sm",
  failedImages,
  onImageError,
}: Readonly<{
  member: CloudWorkspaceMember;
  size?: "sm" | "md";
  failedImages: ReadonlySet<string>;
  onImageError: (url: string) => void;
}>) {
  const showImg = Boolean(member.avatarUrl && !failedImages.has(member.avatarUrl));
  const bg = memberAvatarColor(member.userId);
  const initial = memberAvatarInitial(member.displayName, member.email);
  return (
    <span
      className={`po-member-face po-member-face-${size}${member.working ? " is-working" : ""}`}
      data-member-id={member.userId}
      data-working={member.working ? "true" : undefined}
      style={showImg ? undefined : { background: bg }}
      aria-hidden="true"
    >
      {showImg ? (
        <img
          src={member.avatarUrl!}
          alt=""
          className="po-member-face-img"
          draggable={false}
          onError={() => onImageError(member.avatarUrl!)}
        />
      ) : (
        initial
      )}
    </span>
  );
}

function CloudWorkspaceMembersCard({
  anchorRef,
  title,
  members,
  awayCount,
  failedImages,
  onImageError,
  onPointerEnter,
  onPointerLeave,
}: Readonly<{
  anchorRef: React.RefObject<HTMLButtonElement | null>;
  title: string;
  members: readonly CloudWorkspaceMember[];
  awayCount: number;
  failedImages: ReadonlySet<string>;
  onImageError: (url: string) => void;
  onPointerEnter: () => void;
  onPointerLeave: () => void;
}>) {
  const { t } = useLocalization();
  const { setOverlayRef, overlayPosition } = useAnchoredOverlayPosition({
    open: true,
    anchorRef,
    preferredWidth: POPOVER_WIDTH,
    widthMode: "fixed",
    preferredMaxHeight: 320,
    gap: 6,
    margin: 8,
    alignment: "end",
    placementPreference: "below",
  });

  const subtitleFor = (member: CloudWorkspaceMember) => {
    if (member.working) {
      return member.doing || t("cloud.livery.members.runningAgent");
    }
    if (member.activePath) {
      return t("cloud.livery.members.viewingPath", { path: member.activePath });
    }
    return t("cloud.livery.members.onlineNow");
  };

  return (
    <DesktopOverlayLayer>
      <div
        ref={setOverlayRef}
        className="desktop-cloud-members-card"
        data-cloud-members-card=""
        data-po-scrollbar="content"
        role="dialog"
        aria-label={title}
        onPointerEnter={onPointerEnter}
        onPointerLeave={onPointerLeave}
        style={
          overlayPosition
            ? { left: overlayPosition.left, top: overlayPosition.top, width: overlayPosition.width }
            : { left: 0, top: 0, width: POPOVER_WIDTH, visibility: "hidden" }
        }
      >
        <div className="desktop-cloud-members-card-cap">{title}</div>
        <div className="desktop-cloud-members-card-list">
          {members.map((member) => (
            <div key={member.userId} className="desktop-cloud-members-card-person">
              <MemberFace
                member={member}
                size="md"
                failedImages={failedImages}
                onImageError={onImageError}
              />
              <div className="desktop-cloud-members-card-txt">
                <span className="desktop-cloud-members-card-name" dir="auto">
                  {member.displayName}
                  {member.isCurrentUser && (
                    <span className="desktop-cloud-members-card-you">
                      {" "}({t("cloud.livery.members.you")})
                    </span>
                  )}
                </span>
                <span className="desktop-cloud-members-card-sub">
                  {member.working && (
                    <AgentEntryIcon size={12} strokeWidth={1.85} aria-hidden="true" />
                  )}
                  <span dir="auto">{subtitleFor(member)}</span>
                </span>
              </div>
            </div>
          ))}
        </div>
        {awayCount > 0 && (
          <div className="desktop-cloud-members-card-foot">
            {t("cloud.livery.members.awayCount", { count: awayCount })}
          </div>
        )}
      </div>
    </DesktopOverlayLayer>
  );
}
