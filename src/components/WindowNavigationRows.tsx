import { ArrowLeft, Check, LogIn, Palette, Plus, Settings, UserRound } from "lucide-react";
import { useLocalization } from "@puppyone/localization";
import { LocalIcon } from "@puppyone/shared-ui";
import { DesktopMenuItem, DesktopMenuSeparator } from "./DesktopMenu";
import { useWindowNavigation, type WindowNavigation } from "./WindowNavigation";
import { useDesktopPlatformCapabilities } from "../platform";
import { SpaceMark, openCloudSignInDialog, useSpaceName } from "../features/cloud";
import { LiverySwatch, resolveSpaceLivery } from "../features/cloud/livery";

/** This computer's key among the places; a Space's is its id. */
export const LOCAL_PLACE = "local";

export type WindowNavigationRowsProps = Readonly<{
  /** The place the window shows, marked among the others. */
  current?: string | null;
  /** Back to Home; absent on Home itself. */
  onHome?: () => void;
  onDismiss: () => void;
}>;

export function windowNavigationHasRows(navigation: WindowNavigation | null, onHome?: () => void) {
  return Boolean(onHome || navigation?.onShowPlace || navigation?.account);
}

/**
 * Two levels, Spaces and the folders in them: this menu is the Spaces. Home,
 * then every place with a way to start another Space, then the account.
 * A place opens on Home, scrolled to its folders: Home is the map, so folders
 * are moved between places there, and a place is never a mode the window
 * switches into.
 */
export function WindowNavigationRows({ current = null, onHome, onDismiss }: WindowNavigationRowsProps) {
  const { t } = useLocalization();
  const navigation = useWindowNavigation();
  const platform = useDesktopPlatformCapabilities();
  const spaceName = useSpaceName();
  const showPlace = navigation?.onShowPlace;
  const account = navigation?.account;
  const choose = (action: () => void) => () => { onDismiss(); action(); };
  const row = (place: string) => ({
    "data-window-place": place,
    "aria-current": place === current || undefined,
    trailing: place === current ? <Check size={14} aria-hidden="true" /> : undefined,
    onClick: choose(() => showPlace?.(place)),
  });
  const createSpace = account?.session ? account.onCreateSpace : undefined;
  const currentSpace = current
    ? navigation?.spaces.find((space) => space.id === current) ?? null
    : null;
  const openCurrentSpaceSettings = currentSpace && navigation?.onOpenSpaceSettings
    ? () => navigation.onOpenSpaceSettings?.(currentSpace.id)
    : undefined;
  const sections = [
    onHome && <DesktopMenuItem key="home" data-window-place="home"
      icon={<ArrowLeft className="po-directional-icon" size={15} />} label={t("shell.workspaceSwitcher.home")}
      onClick={choose(onHome)} />,
    showPlace && <div key="places" className="desktop-window-places" data-window-navigation="places">
      <DesktopMenuItem {...row(LOCAL_PLACE)}
        icon={<span className="desktop-window-place-mark" aria-hidden="true"><LocalIcon size={15} strokeWidth={1.75} /></span>}
        label={t(platform?.platform === "macos"
          ? "shell.workspaceSwitcher.location.thisMac"
          : "shell.workspaceSwitcher.location.thisComputer")} />
      {navigation.spaces.map((space) => {
        const livery = resolveSpaceLivery(space);
        const isCurrent = space.id === current;
        return <DesktopMenuItem key={space.id} {...row(space.id)}
          icon={<span className="desktop-window-place-mark" aria-hidden="true"><SpaceMark space={space} size="md" /></span>}
          label={<bdi>{spaceName(space)}</bdi>}
          trailing={<span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <LiverySwatch family={livery.family} seed={livery.seed} width={44} height={16} className="po-livery-chip" />
            {isCurrent && <Check size={14} aria-hidden="true" />}
          </span>} />;
      })}
      {openCurrentSpaceSettings && <DesktopMenuItem data-space-action="livery" icon={<Palette size={15} />}
        label={t("settings.space.livery.title")} onClick={choose(openCurrentSpaceSettings)} />}
      {createSpace && <DesktopMenuItem data-account-row="create-space" icon={<Plus size={15} />}
        label={t("settings.space.create")} onClick={choose(createSpace)} />}
    </div>,
    account && <div key="account" data-window-navigation="account">
      {account.session
        ? <>
          <DesktopMenuItem icon={<UserRound size={15} />} label={t("settings.sidebar.account")}
            data-account-row="account" onClick={choose(account.onOpenAccount)} />
          {account.onOpenSettings && <DesktopMenuItem icon={<Settings size={15} />} label={t("shell.navigation.settings")}
            data-account-row="settings" onClick={choose(account.onOpenSettings)} />}
        </>
        : <SignInRow apiBaseUrl={account.apiBaseUrl} onDismiss={onDismiss} />}
    </div>,
  ].filter(Boolean);
  return <>{sections.flatMap((section, index) => index
    ? [<DesktopMenuSeparator key={`separator-${index}`} />, section]
    : [section])}</>;
}

/** Signed out, the account's place asks to sign in, opening the Cloud explainer dialog. */
function SignInRow({ apiBaseUrl, onDismiss }: { apiBaseUrl: string; onDismiss: () => void }) {
  const { t } = useLocalization();
  return <DesktopMenuItem icon={<LogIn size={15} />} label={t("cloud.auth.signIn")} data-account-row="sign-in"
    onClick={() => { onDismiss(); openCloudSignInDialog(apiBaseUrl); }} />;
}
