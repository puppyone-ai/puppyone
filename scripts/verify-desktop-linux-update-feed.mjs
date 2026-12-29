import { pathToFileURL } from "node:url";
import { verifyDesktopStableUpdateFeeds } from "./release-support/desktop-update-feed-verifier.mjs";
import { getDesktopTargetDefinition } from "./desktop/targets/target-manifest.mjs";
import {
  DESKTOP_PUBLIC_DOWNLOAD_ORIGIN,
  createDesktopLatestReleasePrefix,
  getDesktopTargetUpdateFeedUrl,
} from "../shared/desktop/distribution-contract.mjs";

const coordinate = { channel: "stable", target: getDesktopTargetDefinition("linux-x64") };

export async function verifyLinuxStableUpdateFeed(expectedVersion, fetchImpl = globalThis.fetch) {
  const result = await verifyDesktopStableUpdateFeeds({
    expectedVersion,
    fetchImpl,
    feedUrls: [getDesktopTargetUpdateFeedUrl(coordinate)],
    latestPointerUrl: `${DESKTOP_PUBLIC_DOWNLOAD_ORIGIN}/${createDesktopLatestReleasePrefix(coordinate)}/latest.json`,
    metadataName: "stable-linux.yml",
    platform: "linux",
  });
  console.log(`Verified both Linux x64 update payloads for ${result.version}.`);
  return result;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [flag, version] = process.argv.slice(2);
  if (flag !== "--expected-version" || !version) throw new Error("Expected --expected-version <version>");
  await verifyLinuxStableUpdateFeed(version);
}
