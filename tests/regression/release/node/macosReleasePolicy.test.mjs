import { describe, it, expect } from "./_expect.mjs";
import { readFileSync } from "node:fs";
import packageMetadata from "../../../../package.json" with { type: "json" };
import {
  inspectAtomicStableReleasePublisherWorkflow,
  inspectInternalReleaseWorkflow,
  inspectLegacyArchiveWorkflow,
  inspectReleasePublisherWorkflow,
  inspectRustAcceptanceWorkflow,
  inspectStableReleaseWorkflow,
  inspectUpdateFeedMonitorWorkflow,
} from "../../../../scripts/release-support/internal-release-workflow-policy.mjs";
import {
  getStableReleaseCoordinates,
  inspectMacReleaseReadiness,
} from "../../../../scripts/release-support/macos-release-policy.mjs";
import { resolveDesktopBuildIdentity } from "../../../../shared/desktop-build-identity.mjs";
import { createDesktopElectronBuilderConfig } from "../../../../scripts/desktop/build/create-builder-config.mjs";
import { getDesktopTargetDefinition } from "../../../../scripts/desktop/targets/target-manifest.mjs";

const signingEnvironment = {
  CSC_LINK: "certificate.p12",
  CSC_KEY_PASSWORD: "password",
  APPLE_API_KEY: "AuthKey.p8",
  APPLE_API_KEY_ID: "KEY123",
  APPLE_API_ISSUER: "issuer-id",
};
const stableBuilderConfig = createDesktopElectronBuilderConfig({
  packageMetadata,
  buildInfo: resolveDesktopBuildIdentity({
    baseVersion: packageMetadata.version,
    buildNumber: 42,
    builtAt: "2026-08-29T00:00:00.000Z",
    channel: "stable",
    commitSha: "a".repeat(40),
  }),
  target: getDesktopTargetDefinition("macos-arm64"),
});

describe("macOS stable release policy", () => {
  it("accepts the production package config with complete signing and notarization credentials", () => {
    expect(inspectMacReleaseReadiness({
      packageMetadata,
      builderConfig: stableBuilderConfig,
      env: signingEnvironment,
      platform: "darwin",
    })).toEqual([]);
  });

  it("rejects internal signing overrides and partial notarization credentials", () => {
    const unsafeBuilderConfig = {
      ...stableBuilderConfig,
      mac: {
        ...stableBuilderConfig.mac,
        identity: "-",
        hardenedRuntime: false,
        notarize: false,
        strictVerify: false,
      },
    };
    const errors = inspectMacReleaseReadiness({
      packageMetadata,
      builderConfig: unsafeBuilderConfig,
      env: {
        CSC_IDENTITY_AUTO_DISCOVERY: "false",
        APPLE_ID: "release@example.com",
      },
      platform: "darwin",
    });

    expect(errors).toEqual(expect.arrayContaining([
      expect.stringMatching(/ad-hoc or disabled signing/i),
      expect.stringMatching(/hardenedRuntime/i),
      expect.stringMatching(/notarization credentials are incomplete/i),
      expect.stringMatching(/reserved for internal ad-hoc builds/i),
    ]));
  });

  it("requires upload credentials and a tag matching the package version", () => {
    const errors = inspectMacReleaseReadiness({
      packageMetadata,
      builderConfig: stableBuilderConfig,
      env: {
        ...signingEnvironment,
        PUPPYONE_RELEASE_TAG: "v9.9.9",
      },
      platform: "darwin",
      requireUploadCredentials: true,
    });

    expect(errors).toEqual(expect.arrayContaining([
      expect.stringMatching(/must exactly match package version/i),
      expect.stringMatching(/AWS_ACCESS_KEY_ID/),
      expect.stringMatching(/AWS_SECRET_ACCESS_KEY/),
      expect.stringMatching(/CLOUDFLARE_ACCOUNT_ID/),
    ]));
  });

  it("uses immutable version and mutable latest R2 prefixes", () => {
    const coordinates = getStableReleaseCoordinates({
      packageMetadata,
      env: {
        CLOUDFLARE_ACCOUNT_ID: "account",
        PUPPYONE_RELEASE_TAG: `v${packageMetadata.version}`,
      },
    });
    expect(coordinates).toEqual({
      bucket: "puppyone-desktop",
      endpoint: "https://account.r2.cloudflarestorage.com",
      latestPrefix: "desktop/stable/mac/latest",
      tag: `v${packageMetadata.version}`,
      versionPrefix: `desktop/stable/mac/v${packageMetadata.version}`,
    });
    expect(new URL(stableBuilderConfig.publish[0].url).pathname).toBe(`/${coordinates.latestPrefix}`);
  });
});

describe("Rust desktop acceptance workflow", () => {
  const workflow = readFileSync(
    new URL("../../../../.github/workflows/rust-tests.yml", import.meta.url),
    "utf8",
  );

  it("verifies every release commit without release authority and pins actions", () => {
    expect(inspectRustAcceptanceWorkflow(workflow)).toEqual([]);
    expect(inspectRustAcceptanceWorkflow(
      workflow.replace(/actions\/checkout@[a-f0-9]{40}/, "actions/checkout@v4"),
    )).toEqual(expect.arrayContaining([
      expect.stringMatching(/pinned to full commit SHAs/),
    ]));
  });

  it("rejects a path filter or cancellation of a pinned candidate by ordinary pushes", () => {
    expect(inspectRustAcceptanceWorkflow(
      workflow.replace("  pull_request:\n", "  pull_request:\n    paths: ['puppy-one-rust/**']\n"),
    )).toEqual(expect.arrayContaining([expect.stringMatching(/path filter/)]));
    expect(inspectRustAcceptanceWorkflow(
      workflow.replace(/cancel-in-progress: .+/, "cancel-in-progress: true"),
    )).toEqual(expect.arrayContaining([expect.stringMatching(/must not cancel/)]));
  });
});

describe("macOS internal release workflow", () => {
  it("binds only the four protected staging credentials for the live checks", () => {
    const readWorkflow = (name) => readFileSync(
      new URL(`../../../../.github/workflows/${name}.yml`, import.meta.url), "utf8",
    );
    const caller = readWorkflow("desktop-internal-build").split("\n  live:\n")[1].split("\n  resolve:")[0];
    const callee = readWorkflow("desktop-live-staging");
    const contract = callee.split("\n  workflow_call:\n")[1].split("\n  schedule:")[0];
    const cloud = callee.split("\n  cloud-staging:\n")[1].split("\n  agent-runtimes:")[0];
    expect(caller).toContain("uses: ./.github/workflows/desktop-live-staging.yml");
    expect(caller).toContain("    secrets:\n");
    expect(caller.includes("secrets: inherit")).toBe(false);
    expect(cloud).toContain("environment: staging-live-tests");
    const names = ["STAGING_ACCOUNT_EMAIL", "STAGING_ACCOUNT_PASSWORD", "STAGING_SUPABASE_URL", "STAGING_SUPABASE_ANON_KEY"];
    expect([...caller.matchAll(/\bsecrets\.(\w+)/g)].map(match => match[1]).sort()).toEqual([...names].sort());
    for (const name of names) {
      expect(caller).toContain(name + ": ${{ secrets." + name + " }}");
      expect(contract).toContain("      " + name + ":");
      expect(cloud).toContain("secrets." + name + " != ''");
    }
  });

  it("keeps all three rehearsal builds reachable after the publish-only preflight is skipped", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-internal-build.yml", import.meta.url), "utf8",
    ).replaceAll("\r\n", "\n");
    const jobs = new Map([...workflow.matchAll(/^  ([\w-]+):\n((?:    .*\n|\n)+)/gm)]
      .map(([, name, body]) => [name, body]));
    for (const name of ["mac-app", "mac-sdk", "win-app", "win-sdk", "build-linux", "resolve", "build", "build-windows"]) {
      const job = jobs.get(name);
      const deps = job.match(/^    needs: (.+)$/m)[1].replace(/[\[\]]/g, "").split(", ");
      const required = deps.map(id => "needs." + id + ".result == 'success'");
      expect(job).toContain("    if: ${{ !cancelled() && " + required.join(" && ") + " }}\n");
    }
    for (const name of ["staging-preflight", "live", "attest", "publish", "publish-windows", "publish-linux", "promotion-ready"]) {
      expect(jobs.get(name).match(/^    if: (.+)$/m)[1]).toContain("inputs.publish_release");
    }
  });

  it("builds once and delegates atomic publication", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-internal-build.yml", import.meta.url),
      "utf8",
    );
    expect(inspectInternalReleaseWorkflow(workflow)).toEqual([]);
  });

  it.each([
    ['.event == "push"', "the Internal workflow must require a push CI run on its branch"],
    [".head_sha == env.GITHUB_SHA", "the Internal workflow must match the exact source SHA in returned CI records"],
    ['.status == "completed"', "the Internal workflow must require completed CI records"],
    ['.conclusion == "success"', "the Internal workflow must require successful CI"],
  ])("keeps the green source-branch gate fail-closed without %s", (condition, error) => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-internal-build.yml", import.meta.url), "utf8",
    ).replace(condition, "true");
    expect(inspectInternalReleaseWorkflow(workflow)).toContain(error);
  });

  it("rejects an Internal workflow without the green source-branch gate", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-internal-build.yml", import.meta.url),
      "utf8",
    ).replace("- name: Verify green source branch", "- name: Unverified source");

    expect(inspectInternalReleaseWorkflow(workflow)).toContain(
      "the Internal workflow must reject unverified source commits or other branches",
    );
  });

  it("rejects an Internal workflow that still accepts temporary release branches", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-internal-build.yml", import.meta.url),
      "utf8",
    );
    const allowed = "refs/heads/main | refs/heads/qubits) ;;";
    for (const widened of [
      "refs/heads/main | refs/heads/qubits | refs/heads/release/*) ;;",
      `refs/heads/release/* | ${allowed}`,
      `refs/heads/release/*) ;;\n            ${allowed}`,
      "refs/heads/*) ;;",
    ]) {
      expect(inspectInternalReleaseWorkflow(workflow.replace(allowed, widened))).toContain(
        "the Internal workflow must accept only main and qubits",
      );
    }
  });

  it("rejects an Internal workflow without the Windows Rust GPUI builder", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-internal-build.yml", import.meta.url),
      "utf8",
    ).replace("tools/release/package.py", "npm run package:windows:internal");

    expect(inspectInternalReleaseWorkflow(workflow)).toContain(
      "the Internal Windows build must package the Rust GPUI binary",
    );
  });
});

describe("cross-platform stable release workflow", () => {
  it("builds macOS and Windows in parallel and publishes only their complete Release Set", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-stable-release.yml", import.meta.url),
      "utf8",
    );
    expect(inspectStableReleaseWorkflow(workflow)).toEqual([]);
  });

  it("rejects legacy Electron Windows packaging in Stable", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-stable-release.yml", import.meta.url),
      "utf8",
    ).replaceAll("tools/release/package.py", "npm run package:windows:release");

    expect(inspectStableReleaseWorkflow(workflow)).toEqual(expect.arrayContaining([
      "Stable Windows builds must package the Rust GPUI binary",
      "Stable Windows builds must use the Rust GPUI packager instead of legacy Electron",
    ]));
  });

  it("rejects a workflow that can publish before the Windows build succeeds", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-stable-release.yml", import.meta.url),
      "utf8",
    ).replace("needs: [build-macos, build-windows, upgrade-windows, build-linux, attest-linux]", "needs: build-macos");

    expect(inspectStableReleaseWorkflow(workflow)).toContain(
      "Stable publication must wait for all target builds and the actual product upgrade",
    );
  });

  it("requires both native builders to consume one shared build timestamp", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-stable-release.yml", import.meta.url),
      "utf8",
    ).replace("--built-at \"${{ needs.resolve.outputs.built_at }}\"", "--built-at \"2026-01-01T00:00:00.000Z\"");

    expect(inspectStableReleaseWorkflow(workflow)).toContain(
      "macOS and Windows Stable builders must consume the same build timestamp",
    );
  });

  it("requires an explicit acknowledgement gate before shipping unsigned Windows builds", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-stable-release.yml", import.meta.url),
      "utf8",
    );
    expect(inspectStableReleaseWorkflow(
      workflow.replace("confirm_unsigned_windows_no_auto_update:", "removed_input:"),
    )).toContain(
      "Stable must require an explicit acknowledgement input when shipping unsigned Windows builds",
    );
    expect(inspectStableReleaseWorkflow(
      workflow.replace("tools/release/windows_signing_policy.py", "true"),
    )).toContain(
      "Stable must enforce the unsigned Windows signing policy via the canonical checker",
    );
    expect(inspectStableReleaseWorkflow(
      workflow.replace('default: ""', "default: UNSIGNED-NO-AUTO-UPDATE"),
    )).toContain(
      "Stable must never pre-confirm the unsigned Windows no-auto-update acknowledgement",
    );
  });
});

describe("atomic Stable Release Set publisher", () => {
  it.each(["upload_bundle", "upload_asset_set", "stage_bundle"])("rejects serial %s transfers", task => {
    const workflow = readFileSync(new URL("../../../../.github/workflows/desktop-stable-release-publish.yml", import.meta.url), "utf8")
      .replace(`run_release_targets ${task}`, task);
    expect(inspectAtomicStableReleasePublisherWorkflow(workflow)).toEqual(expect.arrayContaining([
      expect.stringMatching(/must upload all targets concurrently/),
    ]));
  });

  it.each([
    ['--target "${LINUX_BUNDLE_DIRECTORY}" "${PUBLIC_UPDATE_ORIGIN}/${LINUX_LATEST_PREFIX}"', ""],
    ['restore_catalog "${LINUX_CATALOG_KEY}"', ""],
    ['--target "${WINDOWS_BUNDLE_DIRECTORY}" "${PUBLIC_UPDATE_ORIGIN}/${WINDOWS_LATEST_PREFIX}"', ""],
    ["--include-aliases true", "--include-aliases false"],
    ["--concurrency 3", "--concurrency 12"],
    ["# One pool bounds ALL platform/origin requests, including latest aliases.", "node scripts/verify-desktop-release-remote.mjs"],
  ])("rejects missing coverage or an independent verification pool: %s", (before, after) => {
    const workflow = readFileSync(new URL("../../../../.github/workflows/desktop-stable-release-publish.yml", import.meta.url), "utf8")
      .replace(before, after);
    expect(inspectAtomicStableReleasePublisherWorkflow(workflow).length).toBeGreaterThan(0);
  });

  it("validates all targets before mutation and compensates incomplete commits", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-stable-release-publish.yml", import.meta.url),
      "utf8",
    );
    expect(inspectAtomicStableReleasePublisherWorkflow(workflow)).toEqual([]);
  });

  it("rejects the old append-after-publication model", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-stable-release-publish.yml", import.meta.url),
      "utf8",
    ).replace("windows_artifact_name:", "append_github_assets:");

    expect(inspectAtomicStableReleasePublisherWorkflow(workflow)).toContain(
      "atomic Stable publication must never append a platform after release publication",
    );
  });
});

describe("desktop release publisher workflow", () => {
  for (const [caller, publisher, jobs, inspect] of [
    ["desktop-internal-build", "desktop-release-publish", ["publish", "publish-windows", "publish-linux"], inspectInternalReleaseWorkflow],
    ["desktop-stable-release", "desktop-stable-release-publish", ["publish"], inspectStableReleaseWorkflow],
  ]) {
    it(`binds every environment secret explicitly for ${publisher} only`, () => {
      const read = (name) => readFileSync(
        new URL(`../../../../.github/workflows/${name}.yml`, import.meta.url), "utf8",
      );
      const source = read(caller);
      const called = read(publisher);
      const contract = called.split("\n    secrets:\n")[1].split("\n    inputs:")[0];
      const names = new Set([...called.matchAll(/secrets\.([A-Z0-9_]+)/g)].map((m) => m[1]));
      expect(names.has("CLOUDFLARE_ACCOUNT_ID")).toBe(true);
      for (const name of names) {
        expect(contract).toContain("      " + name + ":");
        for (const job of jobs) {
          const call = source.split("\n  " + job + ":\n")[1].split("\n    with:")[0];
          expect(call).toContain("uses: ./.github/workflows/" + publisher + ".yml");
          expect(call).toContain("      " + name + ": ${{ secrets." + name + " }}");
        }
      }
      for (const unsafe of ["secrets: inherit", "AWS_ACCESS_KEY_ID: ${{ secrets.R2_ACCESS_KEY_ID }}",
        "AWS_SECRET_ACCESS_KEY: ${{ secrets.R2_INTERNAL_SECRET_ACCESS_KEY }}"]) {
        expect(inspect(source.replace("jobs:\n", "jobs:\n  stray:\n    " + unsafe + "\n")).length > 0).toBe(true);
      }
    });
  }

  it("publishes immutable GitHub and R2 records before mutable pointers", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-release-publish.yml", import.meta.url),
      "utf8",
    );
    expect(inspectReleasePublisherWorkflow(workflow)).toEqual([]);
  });

  it("prevents Internal publishing to the stable bucket, catalog, or GitHub releases", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-release-publish.yml", import.meta.url),
      "utf8",
    );
    for (const snippet of ["-F draft=false", "desktop/catalog/releases.json", "secrets.R2_ACCESS_KEY_ID",
      "desktop/stable/mac/latest"]) {
      expect(inspectReleasePublisherWorkflow(workflow + "\n" + snippet).length > 0).toBe(true);
    }
    expect(inspectReleasePublisherWorkflow(workflow.replace('if [ "${DRAFT}" != "true" ];', "if false;")))
      .toContain("Internal must reject existing public releases");
    expect(inspectReleasePublisherWorkflow(workflow.replaceAll("--expect-draft true", "--expect-draft false")))
      .toContain("Internal release must remain a draft after verification");
  });

  it("keeps the distribution preflight read-only and ahead of deployment authority", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-release-publish.yml", import.meta.url),
      "utf8",
    ).replace(
      "    permissions:\n      contents: read",
      "    permissions:\n      contents: write",
    );

    expect(inspectReleasePublisherWorkflow(workflow)).toContain(
      "the distribution preflight must override publication authority with a read-only token",
    );
  });
});

describe("desktop legacy archive workflow", () => {
  it("verifies archive copies and catalog state before optional deletion", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-legacy-archive.yml", import.meta.url),
      "utf8",
    );
    expect(inspectLegacyArchiveWorkflow(workflow)).toEqual([]);
  });
});

describe("desktop Stable update feed monitor workflow", () => {
  it("checks every shipped feed on a schedule without deployment authority", () => {
    const workflow = readFileSync(
      new URL("../../../../.github/workflows/desktop-update-feed-monitor.yml", import.meta.url),
      "utf8",
    );
    expect(inspectUpdateFeedMonitorWorkflow(workflow)).toEqual([]);
    expect(inspectUpdateFeedMonitorWorkflow(
      workflow.replace("permissions:\n  contents: read", "permissions:\n  contents: write"),
    )).toEqual(expect.arrayContaining([
      expect.stringMatching(/read-only token/),
      expect.stringMatching(/must not receive repository write permission/),
    ]));
  });
});
