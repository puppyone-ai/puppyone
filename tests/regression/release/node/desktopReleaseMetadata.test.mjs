import assert from "node:assert/strict";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { afterEach, describe, it } from "node:test";
import {
  createChecksumsFile,
  createDesktopReleaseManifest,
  createLatestPointer,
  inspectDesktopReleaseManifest,
  jsonFile,
  mergeReleaseCatalog,
  verifyDesktopReleaseBundle,
} from "../../../../scripts/release-support/desktop-release-metadata.mjs";
import { assertComputerRollout } from "../../../../scripts/release-support/stable-promotion-policy.mjs";
import { assertDesktopBuildInfo, resolveDesktopBuildIdentity } from "../../../../shared/desktop-build-identity.mjs";
import { assertMatchObject } from "./_assert.mjs";

const temporaryDirectories = [];
const commitSha = "a".repeat(40);

afterEach(async () => {
  await Promise.all(temporaryDirectories.splice(0).map((directory) => (
    fs.rm(directory, { recursive: true, force: true })
  )));
});

describe("desktop release metadata", () => {
  it("creates a deterministic internal manifest, checksums file, and latest pointer", async () => {
    const fixture = await createFixture();
    const manifest = await internalManifest(fixture.assets);

    assert.deepEqual(manifest.assets.map((asset) => asset.name), [
      "puppyone-0.1.2-internal.5-arm64.dmg",
      "puppyone-0.1.2-internal.5-arm64.zip",
      "puppyone-desktop-terminal-preview-0.1.2-internal.5.tgz",
    ]);
    assertMatchObject(manifest, {
      schemaVersion: 2,
      baseVersion: "0.1.2",
      version: "0.1.2-internal.5",
      build: { id: "5", platformBuildNumber: "5" },
    });
    assert.equal(
      manifest.assets.find((asset) => asset.kind === "dmg")?.latestAlias,
      "puppyone-latest-arm64.dmg",
    );
    assert.equal(createChecksumsFile(manifest).split("\n").filter(Boolean).length, 3);

    const latest = createLatestPointer(manifest);
    assert.equal(latest.tag, "v0.1.2-internal.5");
    assert.equal(
      latest.assets.find((asset) => asset.kind === "terminal-preview")?.latestUrl,
      "https://downloads.puppyone.ai/desktop/internal/mac/latest/puppyone-terminal-preview-latest-arm64.tgz",
    );
  });

  it("requires signed, notarized updater-ready artifacts for stable releases", async () => {
    const fixture = await createFixture("0.1.2");
    const updaterMetadata = path.join(fixture.directory, "stable-mac.yml");
    await fs.writeFile(updaterMetadata, "version: 0.1.2\n");
    const manifest = await createDesktopReleaseManifest({
      ...baseMetadata(),
      assetPaths: [...fixture.assets.slice(0, 2), updaterMetadata],
      buildInfo: releaseBuildInfo("stable", 6),
      channel: "stable",
      prerelease: false,
      provenance: "pipeline",
      developerIdSigned: true,
      notarized: true,
      r2Prefix: "desktop/stable/mac/v0.1.2",
      tag: "v0.1.2",
      version: "0.1.2",
      promotionSourceTag: "v0.1.2-internal.5",
    });
    manifest.security.developerIdSigned = false;
    manifest.security.notarized = false;
    manifest.assets = manifest.assets.filter((asset) => asset.kind !== "updater-metadata");
    const errors = inspectDesktopReleaseManifest(manifest);
    assert.ok(errors.some((e) => /Developer ID signed/.test(e)));
    assert.ok(errors.some((e) => /notarized/.test(e)));
    assert.ok(errors.some((e) => /stable-mac\.yml/.test(e)));
  });

  it("creates an independently addressable signed Windows NSIS release", async () => {
    const fixture = await createWindowsFixture();
    const manifest = await createDesktopReleaseManifest({
      ...baseMetadata(),
      arch: "x64",
      assetPaths: fixture.assets,
      authenticodeSigned: true,
      authenticodeTimestamped: true,
      buildInfo: releaseBuildInfo("stable", 6),
      channel: "stable",
      prerelease: false,
      provenance: "pipeline",
      publisherNames: ["CN=PuppyOne Test Publisher"],
      r2Prefix: "desktop/stable/windows/v0.1.2/x64",
      tag: "v0.1.2",
      target: "windows-x64",
      version: "0.1.2",
      promotionSourceTag: "v0.1.2-internal.5",
    });

    assertMatchObject(manifest, {
      target: {
        id: "windows-x64",
        platform: "windows",
        arch: "x64",
        updateTrack: "nsis",
      },
      r2: {
        catalogKey: "desktop/stable/windows/x64/nsis/releases.json",
        latestPrefix: "desktop/stable/windows/x64/nsis/latest",
      },
      security: {
        kind: "authenticode",
        signed: true,
        timestamped: true,
        digestAlgorithm: "sha256",
      },
    });
    assert.deepEqual(manifest.assets.map((asset) => asset.kind), [
      "nsis",
      "blockmap",
      "updater-metadata",
    ]);
    assert.ok(createLatestPointer(manifest).assets[0].latestUrl.includes("/desktop/stable/windows/x64/nsis/latest/"));

    manifest.security.timestamped = false;
    assert.ok(
      inspectDesktopReleaseManifest(manifest).includes(
        "signed stable Windows releases must have a trusted timestamp",
      ),
    );
  });

  it("records an explicitly unsigned Stable Windows NSIS release without publisher claims", async () => {
    const fixture = await createWindowsFixture();
    const manifest = await createDesktopReleaseManifest({
      ...baseMetadata(),
      arch: "x64",
      assetPaths: fixture.assets,
      authenticodeSigned: false,
      authenticodeTimestamped: false,
      buildInfo: releaseBuildInfo("stable", 6),
      channel: "stable",
      prerelease: false,
      provenance: "pipeline",
      publisherNames: [],
      r2Prefix: "desktop/stable/windows/v0.1.2/x64",
      tag: "v0.1.2",
      target: "windows-x64",
      version: "0.1.2",
      promotionSourceTag: "v0.1.2-internal.5",
    });

    assert.deepEqual(manifest.security, {
      kind: "authenticode",
      signed: false,
      timestamped: false,
      publisherNames: [],
      digestAlgorithm: "sha256",
    });
    assert.deepEqual(inspectDesktopReleaseManifest(manifest), []);

    manifest.security.timestamped = true;
    manifest.security.publisherNames = ["CN=Unverified Publisher Claim"];
    const errors = inspectDesktopReleaseManifest(manifest);
    assert.ok(errors.includes("unsigned stable Windows releases cannot claim a trusted timestamp"));
    assert.ok(errors.includes("unsigned stable Windows releases cannot claim publisher names"));
  });

  for (const channel of ["internal", "stable"]) {
    it(`requires both Linux GPUI installers and the matching ${channel} feed`, async () => {
      const directory = await fs.mkdtemp(path.join(os.tmpdir(), "puppyone-linux-metadata-"));
      temporaryDirectories.push(directory);
      const internal = channel === "internal";
      const buildInfo = { ...releaseBuildInfo(channel, internal ? 5 : 6), runtime: "gpui", personalComputersEnabled: true };
      const { version } = buildInfo;
      const stem = `puppyone-${version}-linux-x64`;
      const assetPaths = [stem + ".AppImage", stem + ".deb", channel + "-linux.yml"].map((name) => path.join(directory, name));
      await Promise.all(assetPaths.map((file) => fs.writeFile(file, "fixture")));
      const manifest = await createDesktopReleaseManifest({
        ...baseMetadata(), target: "linux-x64", arch: "x64", version, tag: "v" + version,
        assetPaths, buildInfo, channel, prerelease: internal, provenance: "pipeline",
        r2Prefix: `desktop/${channel}/linux/v${version}/x64`,
        promotionSourceTag: internal ? null : "v0.1.2-internal.5",
      });
      assert.equal(manifest.r2.catalogKey, `desktop/${channel}/linux/x64/appimage/releases.json`);
      assert.equal(manifest.security.kind, "linux");
      assert.equal(manifest.build.personalComputersEnabled, true);
      assert.equal(createLatestPointer(manifest).assets.length, 3);
      for (const kind of ["appimage", "deb", "updater-metadata"]) {
        const assets = manifest.assets.filter((asset) => asset.kind !== kind);
        assert.ok(inspectDesktopReleaseManifest({ ...manifest, assets }).some((message) => message.includes(kind)));
      }
      const wrong = structuredClone(manifest);
      wrong.assets[0].name = "puppyone-9.9.9-linux-x64.AppImage";
      assert.ok(inspectDesktopReleaseManifest(wrong).some((message) => message.includes("Unexpected Linux")));
      assert.ok(inspectDesktopReleaseManifest({ ...manifest, security: { kind: "apple" } }).length);
    });
  }

  it("accepts unsigned Windows GPUI Internal and Stable releases with NSIS and portable ZIP (no blockmap)", async () => {
    const directory = await fs.mkdtemp(path.join(os.tmpdir(), "puppyone-windows-gpui-metadata-"));
    temporaryDirectories.push(directory);
    const stableAssets = [
      path.join(directory, "puppyone-0.1.2-x64-setup.exe"),
      path.join(directory, "puppyone-0.1.2-win-x64.zip"),
      path.join(directory, "stable.yml"),
    ];
    await Promise.all(stableAssets.map((p, i) => fs.writeFile(p, `gpui-win-${i}`)));

    const stableManifest = await createDesktopReleaseManifest({
      ...baseMetadata(),
      arch: "x64",
      assetPaths: stableAssets,
      authenticodeSigned: false,
      authenticodeTimestamped: false,
      buildInfo: { ...releaseBuildInfo("stable", 6), runtime: "gpui" },
      channel: "stable",
      prerelease: false,
      provenance: "pipeline",
      publisherNames: [],
      r2Prefix: "desktop/stable/windows/v0.1.2/x64",
      tag: "v0.1.2",
      target: "windows-x64",
      version: "0.1.2",
      promotionSourceTag: "v0.1.2-internal.5",
    });
    assert.deepEqual(inspectDesktopReleaseManifest(stableManifest), []);
    assert.deepEqual(stableManifest.assets.map((asset) => asset.kind), [
      "zip",
      "nsis",
      "updater-metadata",
    ]);

    const withoutZip = structuredClone(stableManifest);
    withoutZip.assets = withoutZip.assets.filter((asset) => asset.kind !== "zip");
    assert.ok(inspectDesktopReleaseManifest(withoutZip).includes("release assets must include a zip"));

    const internalAssets = [
      path.join(directory, "puppyone-0.1.2-internal.5-x64-setup.exe"),
      path.join(directory, "puppyone-0.1.2-internal.5-win-x64.zip"),
      path.join(directory, "internal.yml"),
    ];
    await Promise.all(internalAssets.map((p, i) => fs.writeFile(p, `gpui-int-${i}`)));
    const internalWinManifest = await createDesktopReleaseManifest({
      ...baseMetadata(),
      arch: "x64",
      assetPaths: internalAssets,
      authenticodeSigned: false,
      authenticodeTimestamped: false,
      buildInfo: { ...releaseBuildInfo("internal", 5), runtime: "gpui", personalComputersEnabled: true },
      channel: "internal",
      prerelease: true,
      provenance: "pipeline",
      publisherNames: [],
      r2Prefix: "desktop/internal/windows/v0.1.2-internal.5/x64",
      tag: "v0.1.2-internal.5",
      target: "windows-x64",
      version: "0.1.2-internal.5",
    });
    assert.deepEqual(inspectDesktopReleaseManifest(internalWinManifest), []);
    assert.equal(internalWinManifest.build.personalComputersEnabled, true);
    const invalid = structuredClone(internalWinManifest);
    invalid.build.personalComputersEnabled = "1";
    assert.ok(inspectDesktopReleaseManifest(invalid).some((s) => s.includes("personalComputersEnabled")));
  });

  it("allows a GitHub-backed internal release to be backfilled without a modern Terminal launcher", async () => {
    const fixture = await createFixture();
    const manifest = await createDesktopReleaseManifest({
      ...baseMetadata(),
      assetPaths: fixture.assets.slice(0, 2),
      channel: "internal",
      developerIdSigned: false,
      notarized: false,
      prerelease: true,
      provenance: "backfill",
      r2Prefix: "desktop/internal/mac/v0.1.1-internal.1",
      tag: "v0.1.1-internal.1",
      version: "0.1.1",
    });
    assertMatchObject(manifest, {
      channel: "internal",
      provenance: "backfill",
      github: {
        releaseUrl: "https://github.com/puppyone-ai/puppyone/releases/tag/v0.1.1-internal.1",
      },
    });
  });

  it("merges immutable releases and rejects a conflicting tag", async () => {
    const fixture = await createFixture();
    const manifest = await internalManifest(fixture.assets);
    const catalog = mergeReleaseCatalog(null, manifest, "2026-07-24T12:30:00.000Z");
    assert.deepEqual(catalog.releases.map((release) => release.tag), ["v0.1.2-internal.5"]);
    assert.equal(mergeReleaseCatalog(catalog, manifest, "2026-07-24T12:31:00.000Z").releases.length, 1);

    const conflicting = structuredClone(manifest);
    conflicting.commitSha = "b".repeat(40);
    assert.throws(() => mergeReleaseCatalog(catalog, conflicting), /different immutable release/);
  });

  it("enforces channel-specific catalogs and removes legacy channel pollution", async () => {
    const fixture = await createFixture();
    const internal = await internalManifest(fixture.assets);
    const internalCatalog = mergeReleaseCatalog(
      null,
      internal,
      "2026-07-24T12:30:00.000Z",
      ["internal"],
    );

    const archive = await createDesktopReleaseManifest({
      ...baseMetadata(),
      assetPaths: [fixture.assets[1]],
      channel: "archive",
      commitSha: null,
      developerIdSigned: false,
      notarized: false,
      prerelease: false,
      provenance: "archive",
      r2Prefix: "desktop/archive/mac/v0.1.0-legacy.0",
      tag: "v0.1.0-legacy.0",
      version: "0.1.0",
      workflowRunUrl: null,
    });
    const publicCatalog = mergeReleaseCatalog(
      internalCatalog,
      archive,
      "2026-07-24T12:31:00.000Z",
      ["stable", "archive"],
    );

    assert.deepEqual(publicCatalog.releases.map((release) => release.tag), [
      "v0.1.0-legacy.0",
    ]);
    assert.throws(
      () => mergeReleaseCatalog(
        publicCatalog,
        internal,
        "2026-07-24T12:32:00.000Z",
        ["stable", "archive"],
      ),
      /not allowed in this catalog/,
    );
  });

  it("rejects non-canonical timestamps and credential-bearing release URLs", async () => {
    const fixture = await createFixture();
    const manifest = await internalManifest(fixture.assets);
    manifest.publishedAt = "2026-07-24 12:00:00Z";
    manifest.assets[0].r2.url = "https://token:secret@downloads.puppyone.ai/asset";

    const errors = inspectDesktopReleaseManifest(manifest);
    assert.ok(errors.some((e) => /canonical UTC ISO timestamp/.test(e)));
    assert.ok(errors.some((e) => /invalid R2 coordinates/.test(e)));
  });

  it("represents a pre-pipeline DMG honestly as an archive release", async () => {
    const fixture = await createFixture();
    const manifest = await createDesktopReleaseManifest({
      ...baseMetadata(),
      assetPaths: [fixture.assets[1]],
      channel: "archive",
      commitSha: null,
      developerIdSigned: false,
      notarized: false,
      prerelease: false,
      provenance: "archive",
      r2Prefix: "desktop/archive/mac/v0.1.0-legacy.0",
      tag: "v0.1.0-legacy.0",
      version: "0.1.0",
      workflowRunUrl: null,
    });
    assertMatchObject(manifest, {
      channel: "archive",
      commitSha: null,
      github: { releaseUrl: null },
      assets: [{ github: { url: null } }],
    });
  });

  it("verifies every bundled file and detects asset tampering", async () => {
    const fixture = await createFixture();
    const bundle = path.join(fixture.directory, "bundle");
    await fs.mkdir(path.join(bundle, "assets"), { recursive: true });
    const copied = [];
    for (const assetPath of fixture.assets) {
      const destination = path.join(bundle, "assets", path.basename(assetPath));
      await fs.copyFile(assetPath, destination);
      copied.push(destination);
    }
    const manifest = await internalManifest(copied);
    await fs.writeFile(
      path.join(bundle, "build-info.json"),
      jsonFile(releaseBuildInfo("internal", 5)),
    );
    await fs.writeFile(path.join(bundle, "release.json"), jsonFile(manifest));
    await fs.writeFile(path.join(bundle, "SHA256SUMS"), createChecksumsFile(manifest));
    await fs.writeFile(path.join(bundle, "latest.json"), jsonFile(createLatestPointer(manifest)));
    await fs.writeFile(path.join(bundle, "release-notes.md"), "Internal release.\n");

    const verified = await verifyDesktopReleaseBundle(bundle);
    assertMatchObject(verified, { manifest: { tag: "v0.1.2-internal.5" } });
    await fs.appendFile(copied[0], "tampered");
    await assert.rejects(verifyDesktopReleaseBundle(bundle), /byte length/);
  });
});

async function createFixture(version = "0.1.2-internal.5") {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), "puppyone-release-metadata-"));
  temporaryDirectories.push(directory);
  const assets = [
    path.join(directory, `puppyone-${version}-arm64.zip`),
    path.join(directory, `puppyone-${version}-arm64.dmg`),
    path.join(directory, "puppyone-desktop-terminal-preview-0.1.2-internal.5.tgz"),
  ];
  await Promise.all(assets.map((assetPath, index) => fs.writeFile(assetPath, `asset-${index}`)));
  return { assets, directory };
}

async function createWindowsFixture() {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), "puppyone-windows-release-metadata-"));
  temporaryDirectories.push(directory);
  const assets = [
    path.join(directory, "puppyone-0.1.2-x64-setup.exe"),
    path.join(directory, "puppyone-0.1.2-x64-setup.exe.blockmap"),
    path.join(directory, "stable.yml"),
  ];
  await Promise.all(assets.map((assetPath, index) => fs.writeFile(assetPath, `windows-asset-${index}`)));
  return { assets, directory };
}

function baseMetadata() {
  return {
    arch: "arm64",
    commitSha,
    publicOrigin: "https://downloads.puppyone.ai",
    publishedAt: "2026-07-24T12:00:00.000Z",
    repository: "puppyone-ai/puppyone",
    version: "0.1.2",
    workflowRunUrl: "https://github.com/puppyone-ai/puppyone/actions/runs/123",
  };
}

function internalManifest(assetPaths) {
  const buildInfo = releaseBuildInfo("internal", 5);
  return createDesktopReleaseManifest({
    ...baseMetadata(),
    assetPaths,
    buildInfo,
    channel: "internal",
    developerIdSigned: false,
    notarized: false,
    prerelease: true,
    r2Prefix: "desktop/internal/mac/v0.1.2-internal.5",
    tag: "v0.1.2-internal.5",
    version: buildInfo.version,
  });
}

function releaseBuildInfo(channel, buildNumber) {
  return resolveDesktopBuildIdentity({
    baseVersion: "0.1.2",
    buildNumber,
    builtAt: "2026-07-24T11:55:00.000Z",
    channel,
    commitSha,
    sourceDirty: false,
  });
}

it("binds stable device availability to the approved candidate without widening historical packages", () => {
  const prior = { ...releaseBuildInfo("internal", 4), runtime: "gpui" };
  assert.doesNotThrow(() => assertComputerRollout({ build: {} }, prior, "0"));
  assert.throws(() => assertComputerRollout({ build: {} }, prior, "1"));
  for (const enabled of [true, false]) {
    const source = { build: { personalComputersEnabled: enabled } };
    const info = assertDesktopBuildInfo({ ...prior, personalComputersEnabled: enabled });
    assert.doesNotThrow(() => assertComputerRollout(source, info, enabled ? "1" : "0"));
    assert.throws(() => assertComputerRollout(source, info, enabled ? "0" : "1"));
    assert.throws(() => assertComputerRollout(source, info, "true"));
    assert.throws(() => assertComputerRollout(source, prior, "0"));
  }
  assert.throws(() => assertDesktopBuildInfo({ ...prior, personalComputersEnabled: 0 }));
  assert.throws(() => assertDesktopBuildInfo({ ...prior, runtime: "electron", personalComputersEnabled: true }));
});
