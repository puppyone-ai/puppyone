import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  assertDesktopLatestVersionIsHistoryHead,
  assertDesktopReleaseVersionAdvances,
} from "../../../../scripts/release-support/desktop-release-version-policy.mjs";
import {
  parseDesktopReleaseVersionArguments,
  runDesktopReleaseVersionVerifier,
} from "../../../../scripts/verify-desktop-release-version.mjs";
import { assertMatchObject, createSpy } from "./_assert.mjs";

describe("Desktop release version monotonicity policy", () => {
  it("allows recovery with a version above all history even when latest was rolled back", () => {
    const fixture = stableFixture({ latestVersion: "0.3.11" });
    assertMatchObject(
      assertDesktopReleaseVersionAdvances({ ...fixture, candidateVersion: "0.3.14" }),
      {
        candidateVersion: "0.3.14",
        highestPublishedVersion: "0.3.13",
        latestVersion: "0.3.11",
      },
    );
  });

  for (const candidateVersion of ["0.1.14", "0.3.12", "0.3.13"]) {
    it(`rejects Stable candidate ${candidateVersion} behind existing 0.3.13 history`, () => {
      assert.throws(
        () => assertDesktopReleaseVersionAdvances({
          ...stableFixture({ latestVersion: "0.3.11" }),
          candidateVersion,
        }),
        /must be newer.*0\.3\.13/i,
      );
    });
  }

  it("counts withdrawn releases because installed clients can still run them", () => {
    const fixture = stableFixture({ latestVersion: "0.3.11", withdrawnHead: true });
    assert.throws(
      () => assertDesktopReleaseVersionAdvances({ ...fixture, candidateVersion: "0.3.12" }),
      /highest published version is 0\.3\.13/,
    );
  });

  it("detects a mutable latest pointer behind immutable release history", () => {
    assert.throws(
      () => assertDesktopLatestVersionIsHistoryHead(stableFixture({ latestVersion: "0.3.11" })),
      /latest version 0\.3\.11 is behind.*0\.3\.13/i,
    );
    assert.equal(
      assertDesktopLatestVersionIsHistoryHead(stableFixture({ latestVersion: "0.3.13" })).latestVersion,
      "0.3.13",
    );
  });

  it("enforces canonical Internal build versions", () => {
    const fixture = internalFixture();
    assert.equal(
      assertDesktopReleaseVersionAdvances({ ...fixture, candidateVersion: "0.3.13-internal.34" }).candidateVersion,
      "0.3.13-internal.34",
    );
    assert.throws(
      () => assertDesktopReleaseVersionAdvances({ ...fixture, candidateVersion: "0.3.14" }),
      /internal\.<build>/i,
    );
  });

  it("requires latest.json to be represented in the immutable catalog", () => {
    assert.throws(
      () => assertDesktopLatestVersionIsHistoryHead({
        ...stableFixture({ latestVersion: "0.3.13" }),
        latestPointer: pointer("stable", "0.3.12"),
      }),
      /absent from its release catalog/i,
    );
  });
});

describe("Desktop release version verifier CLI", () => {
  it("parses candidate and monitor modes with trusted default coordinates", () => {
    assertMatchObject(
      parseDesktopReleaseVersionArguments([
        "--channel", "stable",
        "--candidate-version", "0.3.14",
        "--require-latest-history-head",
      ]),
      {
        candidateVersion: "0.3.14",
        channel: "stable",
        requireLatestHistoryHead: true,
        catalogUrl: "https://downloads.puppyone.ai/desktop/catalog/releases.json",
      },
    );
  });

  for (const channel of ["stable", "internal"]) {
    it(`bootstraps ${channel} Linux only when both endpoints return 404`, async () => {
      const fixture = channel === "stable" ? stableFixture() : internalFixture();
      const args = ["--channel", channel, "--linux-candidate", "--candidate-version", fixture.latestPointer.version];
      const missing = () => new Response(null, { status: 404 });
      const present = (url) => Response.json(url.endsWith("releases.json") ? fixture.catalog : fixture.latestPointer);
      const first = await runDesktopReleaseVersionVerifier(args, {
        fetchImpl: (url) => {
          assert.ok(url.startsWith(`https://downloads.puppyone.ai/desktop/${channel}/linux/x64/appimage/`));
          return missing();
        },
      });
      assert.equal(first, null);
      for (const suffix of ["latest.json", "releases.json"]) {
        await assert.rejects(runDesktopReleaseVersionVerifier(args, {
          fetchImpl: (url) => url.endsWith(suffix) ? missing() : present(url),
        }), /Incomplete Linux/);
      }
      await assert.rejects(runDesktopReleaseVersionVerifier(args, { fetchImpl: present }), /must be newer/);
      assert.throws(() => parseDesktopReleaseVersionArguments([...args, "--require-latest-history-head"]));
      assert.throws(() => parseDesktopReleaseVersionArguments([...args.slice(0, -1), "broken"]));
    });
  }

  it("fetches both live contracts and rejects a rollback", async () => {
    const fixture = stableFixture({ latestVersion: "0.3.11" });
    const fetchImpl = createSpy(async (url) => ({
      ok: true,
      json: async () => (url.includes("catalog") ? fixture.catalog : fixture.latestPointer),
    }));

    await assert.rejects(
      runDesktopReleaseVersionVerifier(
        ["--channel", "stable", "--require-latest-history-head"],
        { fetchImpl },
      ),
      /behind published history head/i,
    );
    assert.equal(fetchImpl.calls.length, 2);
  });
});

function stableFixture({ latestVersion = "0.3.13", withdrawnHead = false } = {}) {
  return {
    channel: "stable",
    latestPointer: pointer("stable", latestVersion),
    catalog: {
      schemaVersion: 1,
      product: "puppyone-desktop",
      releases: [
        release("stable", "0.3.11"),
        release("stable", "0.3.13", { withdrawn: withdrawnHead }),
      ],
    },
  };
}

function internalFixture() {
  return {
    channel: "internal",
    latestPointer: pointer("internal", "0.3.13-internal.33"),
    catalog: {
      schemaVersion: 1,
      product: "puppyone-desktop",
      releases: [release("internal", "0.3.13-internal.33")],
    },
  };
}

function pointer(channel, version) {
  return {
    schemaVersion: 2,
    product: "puppyone-desktop",
    channel,
    tag: `v${version}`,
    version,
  };
}

function release(channel, version, extra = {}) {
  return {
    schemaVersion: 2,
    product: "puppyone-desktop",
    channel,
    tag: `v${version}`,
    version,
    ...extra,
  };
}
