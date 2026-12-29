import { createHash } from "node:crypto";
import assert from "node:assert/strict";
import test from "node:test";
import { stablePointer } from "../../../../scripts/desktop-stable-pointer.mjs";
import { assertReleaseCredentialScope } from "../../../../scripts/release-support/desktop-release-auth.mjs";
import worker from "../../../../tools/release/internal-downloads/worker.mjs";

const hash = (text) => createHash("sha256").update(text).digest("hex");
const base = "https://downloads.puppyone.ai/desktop/";
function fixture() {
  const release = { product: "puppyone-desktop", version: "1.2.3", channel: "stable",
    commitSha: "a".repeat(40), sourceDirty: false, buildId: "42", builtAt: "2026-12-01T00:00:00Z" };
  const set = { schemaVersion: 1, product: release.product, release, targets: [],
    targetPolicy: { required: ["macos-arm64", "windows-x64", "linux-x64"] } };
  const manifests = set.targetPolicy.required.map((id) => {
    const [platform, arch] = id.split("-");
    const mac = platform === "macos";
    const formats = mac ? [["arm64.dmg", "dmg"]] : platform === "windows" ? [["x64-setup.exe", "nsis"]]
      : [["linux-x64.AppImage", "appimage"], ["linux-x64.deb", "deb"]];
    const path = mac ? "mac/v1.2.3/" : platform + "/v1.2.3/x64/";
    const raw = JSON.stringify({
      ...release, prerelease: false, tag: "v1.2.3", baseVersion: "1.2.3",
      publishedAt: release.builtAt, build: { id: "42", sourceDirty: false },
      assets: formats.map(([suffix, kind]) => {
        const name = "puppyone-1.2.3-" + suffix;
        return { name, platform, arch, kind, bytes: 17, sha256: hash(name),
          r2: { url: base + "stable/" + path + name } };
      }),
    });
    set.targets.push({ targetId: id, releaseManifestSha256: hash(raw) });
    return raw;
  });
  return [set, ...manifests];
}

test("a website commit requires all three exact manifests, immutable paths and matching identities", () => {
  const [set, mac, win, linux] = fixture();
  assert.deepEqual(Object.keys(stablePointer(set, mac, win, linux).installers).sort(),
    [...set.targetPolicy.required, "linux-x64-deb"].sort());
  assert.throws(() => stablePointer(set, mac, win));
  const broken = JSON.parse(linux);
  broken.assets.pop();
  const changed = structuredClone(set);
  changed.targets[2].releaseManifestSha256 = hash(JSON.stringify(broken));
  assert.throws(() => stablePointer(changed, mac, win, JSON.stringify(broken)), /deb installer/);
  assert.throws(() => stablePointer(set, mac, win + " ", linux));
  assert.throws(() => stablePointer({ ...set, targets: set.targets.slice(0, 1) }, mac, win, linux));
  for (const bad of [win.replace("/stable/", "/internal/"), win.replace("a".repeat(40), "b".repeat(40)),
    win.replace('"stable"', '"internal"'), win.replace("1.2.3", "1.2.2")]) {
    const changed = structuredClone(set);
    changed.targets[1].releaseManifestSha256 = hash(bad);
    assert.throws(() => stablePointer(changed, mac, bad, linux));
  }
});

test("private read grants are checked on every request, including HEAD and ranges", async () => {
  const token = "b".repeat(64);
  const grantKey = "_access/" + hash(token);
  const path = "internal/mac/latest/latest.json";
  let expiry = Date.now() + 60000;
  const INTERNAL = {
    async get(key, options) {
      if (key === grantKey) return expiry ? Response.json({ expiresAt: expiry }) : null;
      assert.equal(key, "desktop/" + path);
      const partial = options.range.has("Range");
      return { body: partial ? "bc" : "abc", httpEtag: '"tag"', size: 3,
        range: partial ? { offset: 1, length: 2 } : undefined,
        writeHttpMetadata(headers) { headers.set("Cache-Control", "public"); } };
    },
    async head(key) { return this.get(key, { range: new Headers() }); },
  };
  const headers = { Authorization: "Bearer " + token };
  const read = (p = path, method = "GET", h = headers) =>
    worker.fetch(new Request(base + p, { method, headers: h }), { INTERNAL });
  assert.equal((await read(path, "GET", {})).status, 401);
  assert.equal((await read(path, "HEAD", {})).status, 401);
  assert.equal((await read("stable/latest.json")).status, 404);
  assert.equal((await read("internal/../stable/latest.json")).status, 404);
  assert.equal((await read(path, "PUT")).status, 405);
  assert.equal((await read(path, "HEAD")).body, null);
  const full = await read();
  assert.equal(await full.text(), "abc");
  assert.equal(full.headers.get("Cache-Control"), "private, no-store");
  const response = await read(path, "GET", { ...headers, Range: "bytes=1-2" });
  assert.equal(response.status, 206);
  assert.equal(response.headers.get("Content-Range"), "bytes 1-2/3");
  assert.equal(await response.text(), "bc");
  expiry = Date.now() - 1;
  assert.equal((await read()).status, 401);
  expiry = null;
  assert.equal((await read()).status, 401);
});

test("release tools keep credentials on the private origin and namespace", () => {
  const headers = { Authorization: "Bearer fixture" };
  assertReleaseCredentialScope(base + "internal/mac/latest/latest.json", headers);
  for (const url of ["https://example.invalid/desktop/internal/file", base + "stable/latest.json", base + "internal/../catalog/releases.json"]) {
    assert.throws(() => assertReleaseCredentialScope(url, headers));
    assertReleaseCredentialScope(url, {});
  }
});
