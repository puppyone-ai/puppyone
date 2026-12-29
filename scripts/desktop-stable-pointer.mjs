import { verifyLinuxStableUpdateFeed } from "./verify-desktop-linux-update-feed.mjs";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";

const product = "puppyone-desktop";
const origin = "https://downloads.puppyone.ai/desktop/stable";
const legacyTargets = ["macos-arm64", "windows-x64"];
const requiredTargets = ["linux-x64", ...legacyTargets];
const installerFormats = {
  "macos-arm64": [["dmg", "-arm64.dmg"]],
  "windows-x64": [["nsis", "-x64-setup.exe"]],
  "linux-x64": [["appimage", "-linux-x64.AppImage"], ["deb", "-linux-x64.deb"]],
};

// This is the website's only mutable release decision. Project it from the
// verified, immutable release set, never from the order of a catalog.
export function stablePointer(set, mac, win, linux) {
  return projectPointer(set, mac, win, linux, requiredTargets);
}

function projectPointer(set, mac, win, linux, targets) {
  const { release, targetPolicy } = set;
  const { version, commitSha } = release;
  assert.equal(set.schemaVersion, 1);
  assert.equal(set.product, product);
  assert.equal(release.product, product);
  assert.equal(release.channel, "stable");
  assert.equal(release.sourceDirty, false);
  assert.ok(Number.isFinite(Date.parse(release.builtAt)));
  assert.match(version, /^\d+\.\d+\.\d+$/);
  assert.match(commitSha, /^[a-f0-9]{40}$/);
  assert.deepEqual([...targetPolicy.required].sort(), targets);
  const tag = "v" + version;
  const installers = {};
  for (const id of targets) {
    const [platform, arch] = id.split("-");
    const apple = platform === "macos";
    const raw = { macos: mac, windows: win, linux }[platform];
    const entries = set.targets.filter((t) => t.targetId === id);
    assert.equal(entries.length, 1);
    assert.equal(entries[0].releaseManifestSha256, createHash("sha256").update(raw).digest("hex"));
    const m = JSON.parse(raw);
    for (const [key, expected] of Object.entries({ product, channel: "stable", version, baseVersion: version, commitSha, tag, prerelease: false })) {
      assert.equal(m[key], expected, id + " " + key);
    }
    assert.equal(m.build.id, release.buildId);
    assert.equal(m.build.sourceDirty, false);
    assert.ok(Number.isFinite(Date.parse(m.publishedAt)));
    const path = apple ? "mac/" + tag : [platform, tag, arch].join("/");
    for (const [format, suffix] of installerFormats[id]) {
      const asset = m.assets.filter((a) => a.platform === platform && a.arch === arch && a.kind === format);
      assert.equal(asset.length, 1, "Expected one " + format + " installer");
      const { name, bytes, sha256, r2, kind } = asset[0];
      assert.equal(name, "puppyone-" + version + suffix);
      assert.ok(Number.isSafeInteger(bytes) && bytes > 0);
      assert.match(sha256, /^[a-f0-9]{64}$/);
      assert.equal(r2.url, [origin, path, name].join("/"));
      const key = format === "deb" ? id + "-deb" : id;
      installers[key] = { name, platform, arch, kind, bytes, sha256, versionedUrl: r2.url, security: m.security };
    }
  }
  return { schemaVersion: 1, product, channel: "stable", version, tag, commitSha, publishedAt: release.builtAt, installers };
}

async function get(path) {
  const response = await fetch(origin + "/" + path, { redirect: "error", signal: AbortSignal.timeout(30000) });
  if (!response.ok) throw new Error(path + " returned " + response.status);
  return Buffer.from(await response.arrayBuffer());
}

export async function verifyPublicPointer() {
  const current = JSON.parse(await get("latest.json"));
  assert.match(current.tag, /^v\d+\.\d+\.\d+$/);
  const { tag } = current;
  const [set, mac, win, macLatest, winLatest] = await Promise.all([
    get("release-sets/" + tag + "/release-set.json"), get("mac/" + tag + "/release.json"),
    get("windows/" + tag + "/x64/release.json"), get("mac/latest/latest.json"), get("windows/x64/nsis/latest/latest.json"),
  ]);
  // The monitor also runs before the first three-platform release. Only the
  // immutable, already published set can select the old two-platform format.
  const published = JSON.parse(set);
  const hasLinux = published.targetPolicy.required.includes("linux-x64");
  const [linux, linuxLatest] = hasLinux ? await Promise.all([
    get("linux/" + tag + "/x64/release.json"), get("linux/x64/appimage/latest/latest.json"),
  ]) : [];
  assert.deepEqual(current, projectPointer(published, mac, win, linux, hasLinux ? requiredTargets : legacyTargets));
  for (const raw of hasLinux ? [macLatest, winLatest, linuxLatest] : [macLatest, winLatest]) {
    const latest = JSON.parse(raw);
    assert.equal(latest.tag, tag);
    assert.equal(latest.channel, "stable");
    assert.equal(latest.commitSha, current.commitSha);
  }
  // Do not follow a leaked redirect or download an installer in the monitor.
  const latestUrl = "https://www.puppyone.ai/api/downloads/desktop/latest";
  const probe = (url) => fetch(url, {
    redirect: "manual", method: "HEAD", signal: AbortSignal.timeout(30000),
  });
  for (const [target, path] of [["macos-arm64", "mac-arm64"], ["windows-x64", "windows-x64"]]) {
    const response = await probe(latestUrl + "/" + path);
    assert.equal(response.status, 302);
    assert.equal(response.headers.get("location"), current.installers[target].versionedUrl);
  }
  if (hasLinux) {
    await verifyLinuxStableUpdateFeed(current.version);
    for (const key of ["linux-x64", "linux-x64-deb"]) {
      const installer = current.installers[key];
      const response = await probe(installer.versionedUrl);
      assert.equal(response.status, 200);
      assert.equal(Number(response.headers.get("content-length")), installer.bytes);
    }
  }
  for (const host of ["downloads", "updates"]) {
    const response = await probe("https://" + host + ".puppyone.ai/desktop/internal/catalog/releases.json");
    assert.ok([401, 403, 404].includes(response.status), "Unexpected Internal response on " + host);
  }
  console.log("Verified public Desktop release " + tag);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [set, mac, win, linux, output] = process.argv.slice(2);
  if (set === "--verify") await verifyPublicPointer();
  else {
    const pointer = stablePointer(JSON.parse(await readFile(set)), await readFile(mac), await readFile(win), await readFile(linux));
    await writeFile(output, JSON.stringify(pointer, null, 2) + "\n");
  }
}
