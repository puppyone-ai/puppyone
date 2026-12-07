/** @vitest-environment happy-dom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DesktopWindowChrome } from "../../../../src/components/DesktopWindowChrome";
import { CloudWorkspaceMemberPeople } from "../../../../src/app/CloudWorkspaceMemberPeople";
import { LiveryBanner, resolveLiveryAccent } from "../../../../src/features/cloud/livery";
import { SpaceLiverySettings } from "../../../../src/features/settings/main/SpaceLiverySettings";
import type { CloudWorkspaceMember } from "../../../../src/features/cloud/workbench/useCloudWorkspacePresence";
import { withTestLocalization } from "../../../support/react/localization";

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
vi.mock("../../../../src/platform/useDesktopPlatformCapabilities", () => ({
  useDesktopPlatformCapabilities: () => ({ platform: "macos", windowChrome: { mode: "overlay" } }),
}));

let root: Root;
let container: HTMLDivElement;

beforeEach(() => {
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(() => {
  act(() => root.unmount());
  document.body.replaceChildren();
  vi.clearAllMocks();
});

const MEMBERS: readonly CloudWorkspaceMember[] = [
  {
    userId: "u-lina",
    displayName: "Lina Chen",
    email: "lina@acme.test",
    avatarUrl: null,
    role: "owner",
    here: true,
    working: true,
    activeAgent: "Puppyone Agent",
    doing: "Update hero section",
    activePath: "docs/hero.md",
    isCurrentUser: true,
  },
  {
    userId: "u-tom",
    displayName: "Tom Wu",
    email: "tom@acme.test",
    avatarUrl: null,
    role: "member",
    here: true,
    working: false,
    activeAgent: null,
    doing: null,
    activePath: "brand/logo.svg",
    isCurrentUser: false,
  },
  {
    userId: "u-mei",
    displayName: "Mei Lin",
    email: "mei@acme.test",
    avatarUrl: null,
    role: "member",
    here: true,
    working: false,
    activeAgent: null,
    doing: null,
    activePath: null,
    isCurrentUser: false,
  },
  {
    userId: "u-jon",
    displayName: "Jon Park",
    email: "jon@acme.test",
    avatarUrl: null,
    role: "member",
    here: true,
    working: false,
    activeAgent: null,
    doing: null,
    activePath: null,
    isCurrentUser: false,
  },
  {
    userId: "u-sara",
    displayName: "Sara Ng",
    email: "sara@acme.test",
    avatarUrl: null,
    role: "viewer",
    here: false,
    working: false,
    activeAgent: null,
    doing: null,
    activePath: null,
    isCurrentUser: false,
  },
];

describe("ADE Header livery and collaborating member faces", () => {
  it("renders livery banner on Cloud Header and leaves local Header plain", async () => {
    const accent = resolveLiveryAccent("stars", 576);
    await act(async () => {
      root.render(
        withTestLocalization(
          <DesktopWindowChrome
            workspaceLocation="cloud"
            livery={<LiveryBanner family="stars" seed={576} />}
            liveryActive
            liveryAccent={accent}
          />,
        ),
      );
    });

    const header = container.querySelector("header.desktop-titlebar") as HTMLElement;
    expect(header.dataset.livery).toBe("true");
    expect(header.style.getPropertyValue("--po-livery-accent")).toBe(accent);
    expect(header.querySelector("[data-livery-family='stars']")).not.toBeNull();

    await act(async () => {
      root.render(withTestLocalization(<DesktopWindowChrome workspaceLocation="local" />));
    });
    const localHeader = container.querySelector("header.desktop-titlebar") as HTMLElement;
    expect(localHeader.dataset.livery).toBeUndefined();
    expect(localHeader.querySelector("[data-livery-family]")).toBeNull();
  });

  it("renders up to 3 online member faces + overflow count and opens the member card", async () => {
    await act(async () => {
      root.render(
        withTestLocalization(
          <CloudWorkspaceMemberPeople members={MEMBERS} spaceName="Acme Studio" />,
        ),
      );
    });

    const pill = container.querySelector("[data-cloud-workspace-members]") as HTMLButtonElement;
    expect(pill).not.toBeNull();
    const faces = [...pill.querySelectorAll("[data-member-id]")];
    expect(faces.map((el) => el.getAttribute("data-member-id"))).toEqual(["u-lina", "u-tom", "u-mei"]);
    expect(faces[0]?.getAttribute("data-working")).toBe("true");
    expect(pill.querySelector(".po-member-face-more")?.textContent).toBe("+1");

    await act(async () => {
      pill.click();
    });

    const card = document.querySelector("[data-cloud-members-card]");
    expect(card).not.toBeNull();
    expect(card?.textContent).toContain("On Acme Studio now");
    expect(card?.textContent).toContain("Lina Chen");
    expect(card?.textContent).toContain("Update hero section");
    expect(card?.textContent).toContain("Viewing brand/logo.svg");
    expect(card?.textContent).toContain("1 away");
  });

  it("lets Space owners pick a livery family and reroll the seed", async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    await act(async () => {
      root.render(
        withTestLocalization(
          <SpaceLiverySettings
            organizationId="org-acme"
            spaceName="Acme Studio"
            liveryFamily="camo"
            liverySeed={445}
            members={[]}
            editable
            disabled={false}
            onSave={onSave}
          />,
        ),
      );
    });

    const tartanBtn = container.querySelector("[data-livery-option='tartan']") as HTMLButtonElement;
    await act(async () => {
      tartanBtn.click();
    });
    expect(onSave).toHaveBeenLastCalledWith({ livery_family: "tartan", livery_seed: 445 });

    const rerollBtn = container.querySelector("[data-space-livery-reroll]") as HTMLButtonElement;
    await act(async () => {
      rerollBtn.click();
    });
    expect(onSave).toHaveBeenCalledTimes(2);
    const secondCall = onSave.mock.calls[1]![0] as { livery_family: string; livery_seed: number };
    expect(secondCall.livery_family).toBe("tartan");
    expect(secondCall.livery_seed).not.toBe(445);
  });
});
