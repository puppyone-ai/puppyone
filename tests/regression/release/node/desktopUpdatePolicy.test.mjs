import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  compareCanonicalDesktopVersions,
  evaluateDesktopUpdateCandidate,
  isDesktopUpdateCandidateNewer,
  parseCanonicalDesktopVersion,
} from "../../../../shared/desktop/update-policy.mjs";
import { assertMatchObject } from "./_assert.mjs";

describe("Desktop updater monotonic version policy", () => {
  for (const [currentVersion, candidateVersion] of [
    ["0.3.13", "0.3.14"],
    ["0.3.13-internal.33", "0.3.13-internal.34"],
    ["0.3.13-internal.33", "0.3.14-internal.1"],
  ]) {
    it(`accepts only a strictly newer candidate (${currentVersion} -> ${candidateVersion})`, () => {
      assertMatchObject(
        evaluateDesktopUpdateCandidate({
          channel: currentVersion.includes("internal") ? "internal" : "stable",
          currentVersion,
          candidateVersion,
        }),
        { allowed: true, relation: "newer" },
      );
    });
  }

  it("implements canonical SemVer prerelease ordering without deployment dependencies", () => {
    const ordered = [
      "1.0.0-alpha",
      "1.0.0-alpha.1",
      "1.0.0-alpha.beta",
      "1.0.0-beta",
      "1.0.0-beta.2",
      "1.0.0-beta.11",
      "1.0.0-rc.1",
      "1.0.0",
    ];
    for (let index = 1; index < ordered.length; index += 1) {
      assert.equal(compareCanonicalDesktopVersions(ordered[index], ordered[index - 1]), 1);
    }
    assert.equal(compareCanonicalDesktopVersions("1.0.0+build.2", "1.0.0+build.1"), 0);
  });

  for (const version of ["01.0.0", "1.01.0", "1.0.01", "1.0.0-alpha.01", "1.0"]) {
    it(`rejects non-canonical SemVer ${version}`, () => {
      assert.equal(parseCanonicalDesktopVersion(version), null);
    });
  }

  for (const [currentVersion, candidateVersion, relation] of [
    ["0.3.13", "0.3.13", "same"],
    ["0.3.13", "0.3.11", "older"],
    ["0.3.13", "0.1.14", "older"],
    ["0.3.13-internal.33", "0.3.13-internal.32", "older"],
  ]) {
    it(`rejects a non-forward candidate (${currentVersion} -> ${candidateVersion})`, () => {
      const options = {
        channel: currentVersion.includes("internal") ? "internal" : "stable",
        currentVersion,
        candidateVersion,
      };
      assertMatchObject(evaluateDesktopUpdateCandidate(options), { allowed: false, relation });
      assert.equal(isDesktopUpdateCandidateNewer(options), false);
    });
  }

  for (const [channel, currentVersion, candidateVersion] of [
    ["stable", "0.3.13", "0.3.14-internal.1"],
    ["internal", "0.3.13-internal.33", "0.3.14"],
  ]) {
    it(`rejects a newer version from the wrong ${channel} channel`, () => {
      assertMatchObject(
        evaluateDesktopUpdateCandidate({ channel, currentVersion, candidateVersion }),
        { allowed: false, channelCompatible: false, relation: "newer" },
      );
    });
  }

  for (const [currentVersion, candidateVersion] of [
    ["not-semver", "0.3.14"],
    ["0.3.13", "v0.3.14"],
    ["0.3.13", " 0.3.14"],
    ["0.3.13", null],
  ]) {
    it(`fails closed for malformed version input (${currentVersion} -> ${candidateVersion})`, () => {
      assertMatchObject(
        evaluateDesktopUpdateCandidate({ channel: "stable", currentVersion, candidateVersion }),
        { allowed: false, relation: "invalid" },
      );
    });
  }
});
