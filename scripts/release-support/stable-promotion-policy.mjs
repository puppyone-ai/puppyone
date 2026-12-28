import {
  assertDesktopReleaseCatalog,
  assertDesktopReleaseManifest,
} from "./desktop-release-metadata.mjs";

export function selectStablePromotionSource({
  catalog,
  baseVersion,
  commitSha,
  sourceTag,
}) {
  assertDesktopReleaseCatalog(catalog);
  if (!/^\d+\.\d+\.\d+$/.test(String(baseVersion ?? ""))) {
    throw new Error("Stable promotion requires a stable semantic base version.");
  }
  if (!/^[a-f0-9]{40}$/.test(String(commitSha ?? ""))) {
    throw new Error("Stable promotion requires a full lowercase Git commit SHA.");
  }
  const expectedTagPattern = new RegExp(
    `^v${escapeRegularExpression(baseVersion)}-internal\\.[1-9]\\d*$`,
  );
  if (!expectedTagPattern.test(String(sourceTag ?? ""))) {
    throw new Error(
      `Stable promotion requires an explicit Internal candidate tag for ${baseVersion}.`,
    );
  }

  const candidates = catalog.releases
    .filter((release) => (
      release.schemaVersion === 2
      && release.channel === "internal"
      && release.provenance === "pipeline"
      && release.baseVersion === baseVersion
      && release.commitSha === commitSha
      && release.tag === sourceTag
      && release.prerelease === true
      && release.build?.sourceDirty === false
      && release.status !== "withdrawn"
      && release.withdrawn !== true
      && release.withdrawnAt == null
    ))
    .sort((left, right) => (
      Date.parse(right.publishedAt) - Date.parse(left.publishedAt)
      || Number(right.build.id) - Number(left.build.id)
    ));

  const source = candidates[0];
  if (!source) {
    throw new Error(
      `Verified Internal candidate ${sourceTag} does not exist for commit ${commitSha}.`,
    );
  }
  assertDesktopReleaseManifest(source);
  return source;
}

function escapeRegularExpression(value) {
  return String(value).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function assertStablePromotionCoordinates({ source, catalogUrl }) {
  const manifest = assertDesktopReleaseManifest(source);
  const catalog = parseCredentialFreeHttpsUrl(catalogUrl, "Internal catalog URL");
  if (!catalog.pathname.startsWith("/desktop/internal/")) {
    throw new Error("Stable promotion requires the catalog under /desktop/internal/.");
  }
  if (!manifest.r2.prefix.startsWith("desktop/internal/")) {
    throw new Error("Stable promotion requires an Internal R2 prefix.");
  }

  const coordinates = [
    ["manifest", manifest.r2.manifestUrl],
    ["checksums", manifest.r2.checksumsUrl],
    ["Build Info", manifest.r2.buildInfoUrl],
    ...manifest.assets.map((asset) => [asset.name, asset.r2.url]),
  ];
  for (const [label, value] of coordinates) {
    const url = parseCredentialFreeHttpsUrl(value, `${label} URL`);
    if (url.origin !== catalog.origin || !url.pathname.startsWith("/desktop/internal/")) {
      throw new Error(
        `${label} URL must stay on ${catalog.origin} under /desktop/internal/.`,
      );
    }
  }
  return manifest;
}

function parseCredentialFreeHttpsUrl(value, label) {
  let url;
  try {
    url = value instanceof URL ? value : new URL(value);
  } catch {
    throw new Error(`${label} must be a valid HTTPS URL.`);
  }
  if (url.protocol !== "https:" || url.username || url.password || url.hash) {
    throw new Error(`${label} must be a credential-free HTTPS URL without a fragment.`);
  }
  return url;
}

/** Do not expand a rollout beyond the verified Internal candidate. Older
 * candidates have no evidence for enabling this capability. */
export function assertComputerRollout(source, buildInfo, requested) {
  const confirmed = source.build?.personalComputersEnabled;
  if (confirmed !== buildInfo.personalComputersEnabled) {
    throw new Error("Internal build-info and release manifest disagree on personal computer availability.");
  }
  if (requested === undefined) return;
  if (requested !== "0" && requested !== "1") {
    throw new Error("Personal computer rollout must be 0 or 1.");
  }
  if ((confirmed ?? false) !== (requested === "1")) {
    throw new Error("Stable personal computer rollout must match its approved Internal candidate.");
  }
}
