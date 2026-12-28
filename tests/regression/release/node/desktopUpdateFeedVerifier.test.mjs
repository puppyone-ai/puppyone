import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  parseDesktopUpdaterMetadata,
  verifyDesktopStableUpdateFeeds,
} from "../../../../scripts/release-support/desktop-update-feed-verifier.mjs";
import {
  parseDesktopUpdateFeedVerifierArguments,
} from "../../../../scripts/verify-desktop-stable-update-feed.mjs";
import { verifyLinuxStableUpdateFeed } from "../../../../scripts/verify-desktop-linux-update-feed.mjs";
import { createSpy } from "./_assert.mjs";

const VERSION = "1.2.3";
const ZIP_SHA512 = Buffer.alloc(64, 1).toString("base64");
const DMG_SHA512 = Buffer.alloc(64, 2).toString("base64");
const METADATA = [
  `version: ${VERSION}`,
  "files:",
  "  - url: PuppyOne-1.2.3-arm64.zip",
  `    sha512: ${ZIP_SHA512}`,
  "    size: 9",
  "  - url: PuppyOne-1.2.3-arm64.dmg",
  `    sha512: ${DMG_SHA512}`,
  "    size: 11",
  "path: PuppyOne-1.2.3-arm64.zip",
  `sha512: ${ZIP_SHA512}`,
  "releaseDate: '2026-07-30T08:00:00.000Z'",
  "",
].join("\n");

describe("Desktop Stable update feed verifier", () => {
  it("parses the controlled updater metadata contract", () => {
    assert.deepEqual(parseDesktopUpdaterMetadata(METADATA), {
      version: VERSION,
      files: [
        { url: "PuppyOne-1.2.3-arm64.zip", sha512: ZIP_SHA512, size: 9 },
        { url: "PuppyOne-1.2.3-arm64.dmg", sha512: DMG_SHA512, size: 11 },
      ],
      path: "PuppyOne-1.2.3-arm64.zip",
      sha512: ZIP_SHA512,
      releaseDate: "2026-07-30T08:00:00.000Z",
    });
  });

  it("verifies the Linux AppImage and Debian package on the production update path", async () => {
    const metadata = METADATA.replaceAll("PuppyOne-1.2.3-arm64.zip", "puppyone-1.2.3-linux-x64.AppImage")
      .replaceAll("PuppyOne-1.2.3-arm64.dmg", "puppyone-1.2.3-linux-x64.deb");
    const fake = createFeedFetch();
    const fetchImpl = async (url, init) => {
      assert.match(String(url), /\/desktop\/stable\/linux\/x64\/appimage\/latest\//);
      if (String(url).endsWith("/stable-linux.yml")) return new Response(metadata);
      return fake(String(url).replace(".AppImage", ".zip"), init);
    };
    const report = await verifyLinuxStableUpdateFeed(VERSION, fetchImpl);
    assert.equal(report.reports[0].payloads.length, 2);
    for (const bad of [metadata.replace(".deb", ".zip"), metadata.replaceAll(".AppImage", ".exe")]) {
      assert.throws(() => parseDesktopUpdaterMetadata(bad, { platform: "linux" }), /both versioned/);
    }
  });

  it("accepts the NSIS executable contract for Windows", () => {
    const metadata = parseDesktopUpdaterMetadata([
      "version: 0.3.20",
      "files:",
      "  - url: puppyone-0.3.20-x64-setup.exe",
      `    sha512: ${ZIP_SHA512}`,
      "    size: 4096",
      "path: puppyone-0.3.20-x64-setup.exe",
      `sha512: ${ZIP_SHA512}`,
      "releaseDate: '2026-09-16T12:00:00.000Z'",
    ].join("\n"), { platform: "windows" });

    assert.equal(metadata.files[0].url, "puppyone-0.3.20-x64-setup.exe");
  });

  it("rejects malformed metadata instead of trusting YAML-like fields", () => {
    assert.throws(
      () => parseDesktopUpdaterMetadata(
        METADATA
          .replace(ZIP_SHA512, "not-a-sha512")
          .replace("releaseDate: '2026-07-30T08:00:00.000Z'", ""),
      ),
      /base64 SHA-512 digest[\s\S]*valid timestamp/,
    );
  });

  it("verifies every registered feed, version alignment, and byte ranges", async () => {
    const feedUrls = [
      "https://updates-one.example/desktop/stable/mac/latest",
      "https://updates-two.example/desktop/stable/mac/latest",
    ];
    const fetchImpl = createFeedFetch();

    const result = await verifyDesktopStableUpdateFeeds({
      attempts: 1,
      expectedVersion: VERSION,
      feedUrls,
      fetchImpl,
      latestPointerUrl: "https://downloads.example/desktop/stable/mac/latest/latest.json",
      retryDelayMs: 0,
      timeoutMs: 1_000,
    });

    assert.equal(result.version, VERSION);
    assert.equal(result.reports.length, 2);
    assert.equal(fetchImpl.calls.length, 7);
    assert.equal(
      fetchImpl.calls.filter(([, init]) => init?.headers?.Range === "bytes=0-0").length,
      4,
    );
  });

  it("rejects a latest pointer that does not match the release being published", async () => {
    await assert.rejects(
      verifyDesktopStableUpdateFeeds({
        attempts: 1,
        expectedVersion: "1.2.4",
        feedUrls: ["https://updates.example/desktop/stable/mac/latest"],
        fetchImpl: createFeedFetch(),
        latestPointerUrl: "https://downloads.example/desktop/stable/mac/latest/latest.json",
        retryDelayMs: 0,
        timeoutMs: 1_000,
      }),
      /reports 1\.2\.3, expected 1\.2\.4/,
    );
  });

  it("rejects origins that do not support exact byte ranges", async () => {
    await assert.rejects(
      verifyDesktopStableUpdateFeeds({
        attempts: 1,
        feedUrls: ["https://updates.example/desktop/stable/mac/latest"],
        fetchImpl: createFeedFetch({ rangeStatus: 200 }),
        latestPointerUrl: "https://downloads.example/desktop/stable/mac/latest/latest.json",
        retryDelayMs: 0,
        timeoutMs: 1_000,
      }),
      /HTTP 200/,
    );
  });

  it("rejects payload size drift between metadata and storage", async () => {
    await assert.rejects(
      verifyDesktopStableUpdateFeeds({
        attempts: 1,
        feedUrls: ["https://updates.example/desktop/stable/mac/latest"],
        fetchImpl: createFeedFetch({ sizeOffset: 1 }),
        latestPointerUrl: "https://downloads.example/desktop/stable/mac/latest/latest.json",
        retryDelayMs: 0,
        timeoutMs: 1_000,
      }),
      /reports 10 bytes, expected 9/,
    );
  });

  it("accepts only the explicit expected-version CLI option", () => {
    assert.deepEqual(
      parseDesktopUpdateFeedVerifierArguments(["--expected-version", VERSION]),
      { expectedVersion: VERSION },
    );
    assert.throws(
      () => parseDesktopUpdateFeedVerifierArguments(["--feed", "unexpected"]),
      /Unknown argument/,
    );
    assert.throws(
      () => parseDesktopUpdateFeedVerifierArguments(["--expected-version"]),
      /requires a value/,
    );
  });

  it("rejects duplicate feed contracts and invalid retry bounds", async () => {
    await assert.rejects(
      verifyDesktopStableUpdateFeeds({
        feedUrls: [
          "https://updates.example/desktop/stable/mac/latest",
          "https://updates.example/desktop/stable/mac/latest",
        ],
        fetchImpl: createFeedFetch(),
      }),
      /must be unique/,
    );
    await assert.rejects(
      verifyDesktopStableUpdateFeeds({
        attempts: 0,
        feedUrls: ["https://updates.example/desktop/stable/mac/latest"],
        fetchImpl: createFeedFetch(),
      }),
      /attempts must be an integer/,
    );
  });
});

function createFeedFetch({ rangeStatus = 206, sizeOffset = 0 } = {}) {
  return createSpy(async (input, init = {}) => {
    const url = String(input);
    if (url.endsWith("/latest.json")) {
      return new Response(JSON.stringify({
        channel: "stable",
        tag: `v${VERSION}`,
        version: VERSION,
      }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }
    if (url.endsWith("/stable-mac.yml")) {
      return new Response(METADATA, {
        status: 200,
        headers: { "Content-Type": "text/yaml" },
      });
    }
    if (init.headers?.Range === "bytes=0-0") {
      const expectedSize = url.endsWith(".zip") ? 9 : 11;
      return new Response(new Uint8Array([1]), {
        status: rangeStatus,
        headers: {
          "Content-Length": rangeStatus === 206 ? "1" : String(expectedSize),
          "Content-Range": `bytes 0-0/${expectedSize + sizeOffset}`,
        },
      });
    }
    return new Response("not found", { status: 404 });
  });
}
