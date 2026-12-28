import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  createDesktopArtifactDescriptor,
} from "../../../../shared/desktop/artifact-contract.mjs";
import {
  getDesktopTargetSecurityPolicy,
  resolveDesktopApplicationIdentity,
} from "../../../../shared/desktop/application-identity.mjs";
import {
  DESKTOP_STABLE_UPDATE_FEED_URL,
  createDesktopLatestReleasePrefix,
  createDesktopReleaseCatalogKey,
  createDesktopImmutableReleasePrefix,
  getDesktopTargetUpdateFeedUrl,
} from "../../../../shared/desktop/distribution-contract.mjs";
import {
  createDesktopTarget,
  createDesktopTargetFromNode,
  desktopPlatformFromNode,
  nodePlatformFromDesktop,
} from "../../../../shared/desktop/platform-contract.mjs";
import {
  resolveDesktopReleaseIdentity,
} from "../../../../shared/desktop/release-identity.mjs";
import {
  assertDesktopTargetManifest,
  createDesktopCiMatrix,
} from "../../../../scripts/desktop/targets/target-manifest.mjs";
import { assertMatchObject } from "./_assert.mjs";

const commitSha = "a".repeat(40);

describe("Desktop platform contract", () => {
  it("normalizes Node identifiers only at the platform boundary", () => {
    assert.equal(desktopPlatformFromNode("darwin"), "macos");
    assert.equal(desktopPlatformFromNode("win32"), "windows");
    assert.equal(desktopPlatformFromNode("linux"), "linux");
    assert.equal(nodePlatformFromDesktop("windows"), "win32");
    assert.deepEqual(createDesktopTargetFromNode({ platform: "darwin", arch: "arm64" }), {
      id: "macos-arm64",
      platform: "macos",
      arch: "arm64",
    });
    assert.throws(() => desktopPlatformFromNode("freebsd"), /unsupported/i);
  });

  it("declares one native contract runner for each initial platform", () => {
    assert.equal(assertDesktopTargetManifest().length, 3);
    assertMatchObject(createDesktopCiMatrix({ scope: "contracts" }).include, [
      { id: "macos-arm64", runner: "macos-15" },
      { id: "windows-x64", runner: "windows-2025" },
      { id: "linux-x64", runner: "ubuntu-24.04" },
    ]);
    assertMatchObject(createDesktopCiMatrix({ scope: "release", channel: "stable" }).include, [
      { id: "macos-arm64", participation: "required" },
      { id: "windows-x64", participation: "required" },
      { id: "linux-x64", participation: "required" },
    ]);
  });
});

describe("Desktop release and target identities", () => {
  it("keeps common release identity separate from target application identity", () => {
    const releaseIdentity = resolveDesktopReleaseIdentity({
      baseVersion: "2.1.0",
      buildNumber: 42,
      builtAt: "2026-08-29T00:00:00.000Z",
      channel: "stable",
      commitSha,
    });
    assert.equal("platformBuildNumber" in releaseIdentity, false);
    assert.equal("platform" in releaseIdentity, false);

    const windowsIdentity = resolveDesktopApplicationIdentity({
      releaseIdentity,
      target: createDesktopTarget({ platform: "windows", arch: "x64" }),
    });
    assertMatchObject(windowsIdentity, {
      platform: "windows",
      arch: "x64",
      applicationId: "ai.puppyone.desktop",
      platformBuildNumber: "42",
      updateFeedUrl: "https://updates.puppyone.ai/desktop/stable/windows/x64/nsis/latest",
    });
  });

  it("preserves the shipped macOS feed while assigning new target coordinates", () => {
    const macos = createDesktopTarget({ platform: "macos", arch: "arm64" });
    const linux = createDesktopTarget({ platform: "linux", arch: "x64" });
    assert.equal(
      getDesktopTargetUpdateFeedUrl({ channel: "stable", target: macos }),
      DESKTOP_STABLE_UPDATE_FEED_URL,
    );
    assert.equal(
      getDesktopTargetUpdateFeedUrl({ channel: "stable", target: linux }),
      "https://updates.puppyone.ai/desktop/stable/linux/x64/appimage/latest",
    );
    assert.equal(
      createDesktopImmutableReleasePrefix({
        channel: "internal",
        releaseTag: "v2.1.0-internal.42",
        target: linux,
      }),
      "desktop/internal/linux/v2.1.0-internal.42/x64",
    );
    const windows = createDesktopTarget({ platform: "windows", arch: "x64" });
    assert.equal(
      createDesktopLatestReleasePrefix({ channel: "stable", target: windows }),
      "desktop/stable/windows/x64/nsis/latest",
    );
    assert.equal(
      createDesktopReleaseCatalogKey({ channel: "stable", target: windows }),
      "desktop/stable/windows/x64/nsis/releases.json",
    );
  });

  it("uses platform-specific security evidence", () => {
    assertMatchObject(
      getDesktopTargetSecurityPolicy({
        channel: "stable",
        target: createDesktopTarget({ platform: "macos", arch: "arm64" }),
      }),
      { kind: "apple", requiresNotarization: true },
    );
    assertMatchObject(
      getDesktopTargetSecurityPolicy({
        channel: "stable",
        target: createDesktopTarget({ platform: "windows", arch: "x64" }),
      }),
      {
        kind: "authenticode",
        requiresAuthenticodeSignature: false,
        allowsUnsignedDistribution: true,
      },
    );

    assertMatchObject(
      createDesktopArtifactDescriptor({
        target: createDesktopTarget({ platform: "linux", arch: "x64" }),
        kind: "appimage",
        updateTrack: "appimage",
        name: "puppyone-2.1.0-x64.AppImage",
        bytes: 10,
        sha256: "b".repeat(64),
        security: { kind: "linux", provenanceAttested: true },
      }),
      {
        platform: "linux",
        security: { kind: "linux", provenanceAttested: true },
      },
    );
  });
});
