import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function workflow(name) {
  return readFileSync(new URL(`../../../../.github/workflows/${name}.yml`, import.meta.url), "utf8");
}

test("both release channels require the same isolated Linux builder without a platform switch", () => {
  for (const [file, channel, gate] of [
    ["desktop-internal-build", "internal", "freeze"],
    ["desktop-stable-release", "stable", "resolve"],
  ]) {
    const caller = workflow(file);
    const job = caller.split("\n  build-linux:\n")[1].split("\n\n")[0];
    assert.ok(job.includes(`needs: ${gate}`));
    assert.ok(job.includes(`channel: ${channel}`));
    assert.ok(job.includes(`needs.${gate}.outputs.built_at`));
    assert.ok(job.includes("inputs.personal_computers"));
    assert.ok(job.includes("uses: ./.github/workflows/desktop-linux-build.yml"));
    assert.doesNotMatch(job, /secrets:/);
    // Only the unconditional dependency check is allowed, never a platform switch.
    const guards = job.split("\n").filter(line => /^\s*if:/.test(line));
    assert.deepEqual(guards, channel === "internal"
      ? ["    if: ${{ !cancelled() && needs.freeze.result == 'success' }}"]
      : []);
    if (channel === "stable") assert.ok(job.includes("inputs.promotion_source_tag"));
    assert.ok(caller.includes("artifact-ids: ${{ needs.build-linux.outputs.artifact_id }}"));
  }
});

test("Linux tests the packaged GPUI installers before creating and uploading the exact verified bundle", () => {
  const source = workflow("desktop-linux-build");
  assert.doesNotMatch(source, /secrets\.|: write|workflow_dispatch:|--skip-build|--clean/);
  assert.equal(source.match(/tools\/release\/package\.py/g)?.length, 1);
  let previous = -1;
  for (const stage of [
    "runs-on: ubuntu-24.04", "--target linux-x64", "./.github/actions/linux-packaging",
    "tools/release/package.py --target linux", "smoke_linux_packages.py", "--release-dir release",
    "create-desktop-release-bundle.mjs create", "-linux-x64.AppImage", "-linux-x64.deb",
    "$CHANNEL-linux.yml", "create-desktop-release-bundle.mjs verify",
    "tools/release/creative_sdk.py verify", "actions/upload-artifact@", "id: upload",
  ]) {
    const index = source.indexOf(stage);
    assert.ok(index > previous, stage);
    previous = index;
  }
});
