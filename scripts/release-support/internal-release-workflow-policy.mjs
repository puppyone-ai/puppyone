const PINNED_ACTION_PATTERN = /uses:\s+actions\/[A-Za-z0-9_.-]+@[a-f0-9]{40}(?:\s+#.*)?$/gm;
const UNPINNED_ACTION_PATTERN = /uses:\s+actions\/[A-Za-z0-9_.-]+@(?![a-f0-9]{40}(?:\s|$))[^ \n]+/g;

// Desktop Internal Release trusts this workflow's push runs, so only superseded
// candidates and pull requests can be cancelled by a later run.
export function inspectRustAcceptanceWorkflow(workflowSource) {
  workflowSource = normalizeNewlines(workflowSource);
  const errors = inspectSource(workflowSource, "Rust desktop acceptance workflow");
  if (errors.length > 0) return errors;
  requireSnippets(workflowSource, errors, [
    ["pull_request:", "Rust desktop acceptance must run for pull requests"],
    ["branches: [qubits, main]", "Rust desktop acceptance must run for pushes to qubits and main"],
    ["cancel-in-progress: ${{ github.event_name == 'pull_request' || (github.event_name == 'push' && github.ref == 'refs/heads/qubits' && github.run_attempt == 1 && contains(github.event.head_commit.message, '[full-ci]')) }}", "a newer ordinary push must not cancel the run a release commit needs"],
    ["permissions:\n  contents: read", "Rust desktop acceptance must use a read-only default token"],
    ["tools/verify.py", "Rust desktop acceptance must run the release verification checks"],
    ["tools/check-test-layout.py", "Rust desktop acceptance must enforce the AST test-layout contract"],
    ["node scripts/check-macos-release-config.mjs", "Rust desktop acceptance must test the release tooling before a release needs it"],
    ["node --test tests/regression/release/node/*.test.mjs", "Rust desktop acceptance must run the shared release-infrastructure test suite"],
    ["name: Build", "Rust desktop acceptance must provide the required Build status check"],
    ["if: always()", "a failed or skipped acceptance must reach the required Build gate"],
    ['python3 -B tools/ci_plan.py --gate', "acceptance must pass before the Build gate succeeds"],
  ]);
  forbidSnippets(workflowSource, errors, [
    ["paths:", "a path filter would leave release commits without the run Internal releases require"],
    ["paths-ignore:", "a path filter would leave release commits without the run Internal releases require"],
    ["contents: write", "Rust desktop acceptance must not receive repository write permission"],
    ["id-token: write", "Rust desktop acceptance must not receive an OIDC publication token"],
    ["CSC_LINK", "Rust desktop acceptance must not receive Apple signing credentials"],
    ["R2_ACCESS_KEY_ID", "Rust desktop acceptance must not receive R2 publication credentials"],
    ["R2_SECRET_ACCESS_KEY", "Rust desktop acceptance must not receive R2 publication credentials"],
    ["CLOUDFLARE_ACCOUNT_ID", "Rust desktop acceptance must not receive release publication credentials"],
  ]);
  inspectPinnedActions(workflowSource, errors);
  return errors;
}

export function inspectInternalReleaseWorkflow(workflowSource) {
  workflowSource = normalizeNewlines(workflowSource);
  const errors = inspectSource(workflowSource, "internal release workflow");
  if (errors.length > 0) return errors;
  // Match the entire allowlist and the rejecting default, not a suffix of a broader case arm.
  const branchGuard = /^[ \t]*case "\$\{GITHUB_REF\}" in\n[ \t]*refs\/heads\/main \| refs\/heads\/qubits\) ;;\n[ \t]*\*\)\n[ \t]*echo [^\n]+\n[ \t]*exit 1\n[ \t]*;;\n[ \t]*esac$/m;
  if (!branchGuard.test(workflowSource)) errors.push("the Internal workflow must accept only main and qubits");
  requireSnippets(workflowSource, errors, [
    ["runs-on: macos-15", "the internal build must use the pinned arm64 macOS runner"],
    ["build-windows:", "the Internal workflow must build Windows in its own native job"],
    ["build-linux:", "the Internal workflow must build Linux in its own native job"],
    ["runs-on: windows-2025", "the Internal Windows build must use the pinned Windows runner"],
    ["publish_release:", "the internal workflow must expose one atomic publish switch"],
    ["needs: [build, build-windows, build-linux, live, attest]", "Internal needs real installation and live staging checks before publication"],
    ["test \"$CI_RUN_ID\" = \"$PINNED_PUSH\"", "Internal must not silently switch acceptance runs"],
    ["product_upgrade.py internal", "Internal must launch and uninstall the actual Windows product"],
    ["Test shared release-infrastructure and Rust release tooling", "the internal build must run shared release-infrastructure and Rust release tooling tests on macOS"],
    ["npm run test:release-infra", "the Internal build must run release-infrastructure and updater P0 regressions before packaging"],
    ["Verify Internal release version moves forward", "the Internal build must reject non-monotonic release versions"],
    ["verify-desktop-release-version.mjs", "the Internal build must use the canonical release version verifier"],
    ["actions: read", "the Internal build must have least-privilege access to verify source CI"],
    ["- name: Verify green source branch", "the Internal workflow must reject unverified source commits or other branches"],
    ["-f branch=\"${GITHUB_REF_NAME}\"", "the Internal workflow must verify CI on the branch it builds from"],
    ["actions/workflows/rust-tests.yml/runs", "the Internal workflow must verify the exact commit's Rust desktop acceptance result"],
    [".event == \"push\"", "the Internal workflow must require a push CI run on its branch"],
    [".head_sha == env.GITHUB_SHA", "the Internal workflow must match the exact source SHA in returned CI records"],
    [".status == \"completed\"", "the Internal workflow must require completed CI records"],
    [".conclusion == \"success\"", "the Internal workflow must require successful CI"],
    ["scripts/prepare-desktop-build.mjs", "the Internal workflow must use the canonical Build Identity resolver"],
    ["--channel internal", "the Internal workflow must resolve only the Internal build channel"],
    ["--target macos-arm64", "the Internal workflow must resolve its build target through the target manifest"],
    ["--target windows-x64", "the Internal workflow must resolve its Windows target through the target manifest"],
    ["tools/release/package-macos.py", "the Internal workflow must package the prepared identity"],
    ["tools/release/package.py", "the Internal Windows build must package the Rust GPUI binary"],
    ["fetch-pdfium.py --target win-x64", "the Internal Windows build must fetch the pinned Windows PDFium runtime"],
    ["Smoke-test Windows Internal NSIS installation", "the Internal Windows build must smoke-test silent NSIS installation"],
    ["Verify packaged Internal Build Identity", "the Internal workflow must inspect packaged identity"],
    ["--build-info generated/desktop-build-info.json", "release metadata must consume resolved Build Identity"],
    ["Create self-describing release bundle", "the internal build must create release metadata"],
    ["Create self-describing Windows Internal release bundle", "the internal Windows build must create release metadata"],
    ["actions/attest@", "published internal binaries must receive build provenance"],
    ["uses: ./.github/workflows/desktop-release-publish.yml", "the internal workflow must use the canonical publisher"],
    ["publish-windows:", "the internal workflow must publish the Windows Internal bundle"],
    ["publish-linux:", "the internal workflow must publish the Linux Internal bundle"],
    ["target_id: windows-x64", "the internal Windows publisher must declare the windows-x64 target"],
    ["target_id: linux-x64", "the internal Linux publisher must declare the linux-x64 target"],
    ["r2-prefix \"desktop/internal/mac/${RELEASE_TAG}\"", "the internal manifest must use the internal R2 channel"],
  ]);
  requireJobSnippet(workflowSource, errors, "promotion-ready", "needs: [freeze, build, build-windows, build-linux, live, attest, publish, publish-windows, publish-linux]", "only a published release set may qualify for Stable");
  requireJobSnippet(workflowSource, errors, "staging-preflight", "environment: staging-live-tests", "check protected staging access before compilation");
  requireJobSnippet(workflowSource, errors, "staging-preflight", "CLOUD_SCREEN_DOCKER_CONTAINER", "preflight the Screen runner before compilation");
  requireJobSnippet(workflowSource, errors, "freeze", "needs: staging-preflight", "preflight live dependencies before compiling Internal");
  requireJobSnippet(workflowSource, errors, "attest", "needs: [build, build-windows, build-linux, live]", "Internal provenance must follow all three installations and live checks");
  requireJobSnippet(workflowSource, errors, "resolve", "group: ${{ needs.freeze.outputs.gate_group }}", "Internal must queue behind the selected acceptance");
  inspectPublisherBindings(workflowSource, errors, ["publish", "publish-windows", "publish-linux"], "R2_INTERNAL_");
  for (const job of ["build", "build-windows", "build-linux"]) {
    for (const snippet of [": write", "secrets.", "actions/attest@"]) {
      forbidJobSnippet(workflowSource, errors, job, snippet, "Internal packagers must have read-only access");
    }
  }
  forbidSnippets(workflowSource, errors, [
    ["upload_r2:", "R2 and GitHub publication must not be independently selectable"],
    ["create_github_release:", "R2 and GitHub publication must not be independently selectable"],
    ["R2_ACCESS_KEY_ID", "the build job must not receive R2 deployment credentials"],
    ["desktop/stable/mac", "the ad-hoc internal workflow must never write to the stable channel"],
    ["INPUT_RELEASE_TAG", "callers must not hand-compose Internal release tags"],
    ["TAG=\"v${VERSION}-internal.", "the workflow must not construct versions independently"],
  ]);
  assertOrder(workflowSource, errors, [
    "Verify Internal release version moves forward",
    "Verify green source branch",
    "Resolve immutable release identity",
    "Install locked dependencies",
    "Test shared release-infrastructure and Rust release tooling",
    "Build ad-hoc macOS package",
    "Verify packaged Internal Build Identity",
    "Create self-describing release bundle",
    "Upload build-once release bundle",
    "Upload build-once Windows Internal release bundle",
    "Attest published binaries and checksums",
  ], "Internal build");
  inspectPinnedActions(workflowSource, errors);
  return errors;
}

export function inspectStableReleaseWorkflow(workflowSource) {
  workflowSource = normalizeNewlines(workflowSource);
  const errors = inspectSource(workflowSource, "stable release workflow");
  if (errors.length > 0) return errors;
  requireSnippets(workflowSource, errors, [
    ["workflow_dispatch:", "Stable publication must require an explicit operator action"],
    ["promotion_source_tag:", "Stable publication must require the exact tested Internal candidate"],
    ["Exact installed and approved Internal candidate tag", "the promotion input must describe installed-candidate approval"],
    ["windows_signing:", "Stable publication must declare its Windows signing policy explicitly"],
    ["default: unsigned", "Stable must default to the currently supported unsigned Windows policy"],
    ["confirm_unsigned_windows_no_auto_update:", "Stable must require an explicit acknowledgement input when shipping unsigned Windows builds"],
    ["Enforce Windows unsigned auto-update acknowledgement", "Stable must enforce the unsigned Windows auto-update acknowledgement before building"],
    ["tools/release/windows_signing_policy.py", "Stable must enforce the unsigned Windows signing policy via the canonical checker"],
    ["resolve:", "Stable must resolve one shared cross-platform release identity"],
    ["Resolve one cross-platform build timestamp", "Stable targets must share one canonical build timestamp"],
    ["build-macos:", "Stable must build macOS in its own native job"],
    ["build-windows:", "Stable must build Windows in its own native job"],
    ["build-linux:", "Stable must build Linux in its own native job"],
    ["runs-on: macos-15", "the stable build must pin its macOS runner"],
    ["runs-on: windows-2025", "the stable build must pin its Windows runner"],
    ["needs: [build-macos, build-windows, upgrade-windows, build-linux, attest-linux]", "Stable publication must wait for all target builds and the actual product upgrade"],
    ["product_upgrade.py upgrade", "Stable must exercise an actual previous public Windows release"],
    ["CANDIDATE_SHA256: ${{ needs.build-windows.outputs.installer_digest }}", "Stable upgrade must consume the exact verified installer"],
    ["name: desktop-signing", "both Stable builders must share the protected signing approval"],
    ["--built-at \"${{ needs.resolve.outputs.built_at }}\"", "both targets must consume the shared build timestamp"],
    ["Test shared release-infrastructure and Rust release tooling", "the stable build must run shared release-infrastructure and Rust release tooling tests on macOS"],
    ["npm run test:release-infra", "the Stable build must run release-infrastructure and updater P0 regressions before signing"],
    ["Verify Stable release version moves forward", "the Stable build must reject non-monotonic release versions"],
    ["verify-desktop-release-version.mjs", "the Stable build must use the canonical release version verifier"],
    ["Prepare release application without deployment secrets", "stable application preparation must be secretless"],
    ["Verify exact Internal promotion source", "Stable must be promoted from verified Internal evidence"],
    ["verify-stable-promotion-source.mjs", "Stable must use the canonical promotion verifier"],
    ["INTERNAL_TAG: ${{ inputs.promotion_source_tag }}", "Stable must bind the operator-selected candidate without script interpolation"],
    ['--source-tag "$INTERNAL_TAG"', "Stable macOS must verify the selected Internal candidate"],
    ['--source-tag "$env:INTERNAL_TAG"', "Stable Windows must verify the selected Internal candidate"],
    ["--target macos-arm64", "Stable must resolve its build target through the target manifest"],
    ["Sign, notarize, and verify release package", "stable packaging must sign and notarize"],
    ["APPLE_API_KEY_BASE64", "stable CI must receive the App Store Connect key as base64 secret material"],
    ["export APPLE_API_KEY=\"${api_key_path}\"", "stable CI must pass notarytool a materialized API key file path"],
    ["trap 'rm -f \"${api_key_path}\"' EXIT", "stable CI must remove materialized notarization key material"],
    ["Create self-describing stable release bundle", "the stable build must create release metadata"],
    ["Package explicitly unsigned Windows release", "Stable must expose its explicit unsigned Windows packaging path"],
    ["tools/release/package.py", "Stable Windows builds must package the Rust GPUI binary"],
    ["fetch-pdfium.py --target win-x64", "Stable Windows builds must fetch the pinned Windows PDFium runtime"],
    ["--windows-signing-mode unsigned", "unsigned Windows packages must be verified under the unsigned policy"],
    ["Verify explicitly unsigned Windows binaries", "Stable must reject accidentally signed unsigned-mode binaries"],
    ["Sign and package Windows release", "Stable must retain the optional Authenticode path"],
    ["Signing certificate subject does not match WINDOWS_SIGNER_SUBJECT", "Stable must reject unexpected Windows certificate material"],
    ["Smoke-test NSIS installation", "Stable must install the selected Windows package"],
    ["Create self-describing Windows Stable release bundle", "Stable must create Windows release metadata"],
    ["actions/attest@", "stable binaries must receive build provenance"],
    ["uses: ./.github/workflows/desktop-stable-release-publish.yml", "Stable releases must use the atomic Release Set publisher"],
    ["macos_artifact_name: ${{ needs.build-macos.outputs.artifact_name }}", "Stable publication must hand off the macOS bundle"],
    ["windows_artifact_name: ${{ needs.build-windows.outputs.artifact_name }}", "Stable publication must hand off the Windows bundle"],
    ["--target linux-x64", "Stable promotion must verify the matching Linux Internal source"],
    ["desktop/internal/linux/x64/appimage/releases.json", "Stable must use the Linux Internal catalog"],
    ["linux_artifact_name: ${{ needs.build-linux.outputs.artifact_name }}", "Stable publication must hand off the Linux bundle"],
    ["--build-info generated/desktop-build-info.json", "Stable release metadata must consume Build Identity"],
    ["--promotion-source-tag", "Stable release metadata must retain Internal promotion evidence"],
  ]);
  requireJobSnippet(workflowSource, errors, "upgrade-windows", "product_upgrade.py signed-update", "signed Windows updates require the real product updater test");
  inspectPublisherBindings(workflowSource, errors, ["publish"], "R2_");
  forbidSnippets(workflowSource, errors, [
    ["push:\n    tags:", "pushing a Stable tag must not publish without explicit candidate selection"],
    ["gh release create", "the stable build must delegate GitHub publication to the canonical publisher"],
    ["uses: ./.github/workflows/desktop-release-publish.yml", "Stable must not use the single-target publisher"],
    ["npm run prepare:windows:release", "Stable Windows builds must use the Rust GPUI packager instead of legacy Electron"],
    ["npm run package:windows:", "Stable Windows builds must use the Rust GPUI packager instead of legacy Electron"],
    ["default: UNSIGNED-NO-AUTO-UPDATE", "Stable must never pre-confirm the unsigned Windows no-auto-update acknowledgement"],
  ]);
  requireOccurrences(
    workflowSource,
    errors,
    "name: desktop-signing",
    2,
    "macOS and Windows Stable builders must use the same protected approval environment",
  );
  requireOccurrences(
    workflowSource,
    errors,
    "--built-at \"${{ needs.resolve.outputs.built_at }}\"",
    2,
    "macOS and Windows Stable builders must consume the same build timestamp",
  );
  assertOrder(workflowSource, errors, [
    "Install locked dependencies without deployment secrets",
    "Verify Stable release version moves forward",
    "Test shared release-infrastructure and Rust release tooling",
    "Verify exact Internal promotion source",
    "Prepare release application without deployment secrets",
    "Sign, notarize, and verify release package",
    "Create self-describing stable release bundle",
    "Attest stable binaries and checksums",
    "Upload build-once stable release bundle",
    "Install locked dependencies without signing or deployment secrets",
    "Test Windows release contracts",
    "Prepare Windows release application without signing secrets",
    "Sign and package Windows release",
    "Package explicitly unsigned Windows release",
    "Verify Authenticode signature, SHA-256 digest, and trusted timestamp",
    "Verify explicitly unsigned Windows binaries",
    "Smoke-test NSIS installation",
    "Create self-describing Windows Stable release bundle",
    "Attest Windows Stable binaries and checksums",
    "Upload build-once Windows Stable release bundle",
  ], "stable build");
  inspectPinnedActions(workflowSource, errors);
  return errors;
}

export function inspectAtomicStableReleasePublisherWorkflow(workflowSource) {
  workflowSource = normalizeNewlines(workflowSource);
  const errors = inspectSource(workflowSource, "atomic Stable release publisher workflow");
  if (errors.length > 0) return errors;
  for (const [stage, task] of [
    ["Upload all immutable R2 releases", "upload_bundle"],
    ["Upload all target asset sets to the draft", "upload_asset_set"],
    ["Stage non-pointer latest payloads for all platforms", "stage_bundle"],
  ]) {
    requireStageSnippet(workflowSource, errors, stage,
      "source scripts/release-support/parallel-release-targets.sh",
      `${stage} must load the shared writer-draining transfer helper`);
    requireStageSnippet(workflowSource, errors, stage, `run_release_targets ${task}`,
      `${stage} must upload all targets concurrently and wait for all writers`);
  }
  for (const [stage, targets, extra] of [
    ["Verify all immutable releases and commit the Release Set", [
      '--target "${MACOS_BUNDLE_DIRECTORY}" "${PUBLIC_DOWNLOAD_ORIGIN}/${MACOS_R2_PREFIX}"',
      '--target "${WINDOWS_BUNDLE_DIRECTORY}" "${PUBLIC_DOWNLOAD_ORIGIN}/${WINDOWS_R2_PREFIX}"',
      '--target "${LINUX_BUNDLE_DIRECTORY}" "${PUBLIC_DOWNLOAD_ORIGIN}/${LINUX_R2_PREFIX}"',
    ], "--include-metadata true"],
    ["Verify complete public Stable transaction", [
      '--target "${MACOS_BUNDLE_DIRECTORY}" "${PUBLIC_DOWNLOAD_ORIGIN}/${MACOS_LATEST_PREFIX}"',
      '--target "${WINDOWS_BUNDLE_DIRECTORY}" "${PUBLIC_DOWNLOAD_ORIGIN}/${WINDOWS_LATEST_PREFIX}"',
      '--target "${LINUX_BUNDLE_DIRECTORY}" "${PUBLIC_DOWNLOAD_ORIGIN}/${LINUX_LATEST_PREFIX}"',
      '--target "${MACOS_BUNDLE_DIRECTORY}" "${PUBLIC_UPDATE_ORIGIN}/${MACOS_LATEST_PREFIX}"',
      '--target "${WINDOWS_BUNDLE_DIRECTORY}" "${PUBLIC_UPDATE_ORIGIN}/${WINDOWS_LATEST_PREFIX}"',
      '--target "${LINUX_BUNDLE_DIRECTORY}" "${PUBLIC_UPDATE_ORIGIN}/${LINUX_LATEST_PREFIX}"',
    ], "--include-aliases true"],
  ]) {
    for (const snippet of [...targets, "--concurrency 3", extra]) {
      requireStageSnippet(workflowSource, errors, stage, snippet,
        `${stage} must verify every target in one bounded pool: ${snippet}`);
    }
    const start = workflowSource.indexOf(`- name: ${stage}`);
    const end = workflowSource.indexOf("\n      - name:", start + 1);
    const body = workflowSource.slice(start, end < 0 ? undefined : end);
    if ((body.match(/node scripts\/verify-desktop-release-remote\.mjs/g) ?? []).length !== 1
        || /for origin in/.test(body)) {
      errors.push(`${stage} must share one verifier invocation across all platforms and origins`);
    }
  }
  requireSnippets(workflowSource, errors, [
    ["workflow_call:", "the atomic Stable publisher must only be callable by the build workflow"],
    ["group: desktop-release-publish", "all release channels must share one publication lock"],
    ["name: desktop-stable", "Stable publishing secrets must remain environment-scoped"],
    ["MACOS_BUNDLE_DIRECTORY:", "the publisher must consume the macOS bundle"],
    ["WINDOWS_BUNDLE_DIRECTORY:", "the publisher must consume the Windows bundle"],
    ["LINUX_BUNDLE_DIRECTORY:", "the publisher must consume the Linux bundle"],
    ["Download macOS build-once release bundle", "the publisher must download the macOS build-once artifact"],
    ["Download Windows build-once release bundle", "the publisher must download the Windows build-once artifact"],
    ["Download Linux build-once release bundle", "the publisher must download the Linux build-once artifact"],
    ["Validate complete macOS, Windows and Linux Release Set before mutation", "all target bundles must validate before publication mutates external state"],
    ["create-desktop-release-set.mjs", "the publisher must enforce the required-target Release Set policy"],
    ["Reject non-monotonic versions and unhealthy existing feeds before publication", "all existing Stable channels must pass preflight"],
    ["Upload all immutable R2 releases", "the publisher must stage all immutable target bundles"],
    ["Verify all immutable releases and commit the Release Set", "the publisher must verify all immutable target bundles"],
    ["desktop/stable/release-sets/${RELEASE_TAG}/release-set.json", "the complete Release Set must have an immutable commit marker"],
    ["Create one GitHub draft for the complete release set", "the publisher must create one draft for all target sets"],
    ["Upload all target asset sets to the draft", "all target asset sets must reach the same GitHub draft"],
    ["Verify all target asset sets before publication", "all target asset sets must be digest-verified before publication"],
    ["Snapshot current mutable Stable state", "the publisher must snapshot all mutable targets before commit"],
    ["Stage non-pointer latest payloads for all platforms", "the publisher must stage non-pointer payloads before the public commit"],
    ["Publish the verified complete GitHub Release", "the publisher must publish one verified cross-platform GitHub Release"],
    ["Commit all Stable pointer sets and catalogs", "all target pointers and catalogs must be committed together"],
    ["Verify complete public Stable transaction", "the publisher must verify the complete public transaction"],
    ["Roll back all mutable target states after an incomplete commit", "an incomplete mutable commit must compensate all target states"],
    ["--key desktop/stable/latest.json", "publish the website pointer"],
    ["--if-match", "protect the website commit against concurrent changes"],
    ["steps.transaction_complete.outcome != 'success'", "rollback must remain armed until complete transaction verification"],
    ["verify-desktop-stable-update-feed.mjs --expected-version", "the macOS feed must match the published version"],
    ["verify-desktop-linux-update-feed.mjs --expected-version", "the Linux feed must match the published version"],
    ["--linux-candidate", "check Linux history before publishing"],
    ["--linux-bundle", "verify the Linux bundle before publication"],
    ["restore_prefix \"${LINUX_LATEST_PREFIX}\"", "restore Linux latest on failure"],
    ["restore_catalog \"${LINUX_CATALOG_KEY}\"", "restore Linux catalog on failure"],
    ["verify-desktop-windows-update-feed.mjs --expected-version", "the Windows feed must match the published version"],
  ]);
  forbidSnippets(workflowSource, errors, [
    ["append_github_assets", "atomic Stable publication must never append a platform after release publication"],
    ["--clobber", "atomic Stable publication must never overwrite an existing GitHub asset"],
  ]);
  assertOrder(workflowSource, errors, [
    "Download macOS build-once release bundle",
    "Download Windows build-once release bundle",
    "Download Linux build-once release bundle",
    "Validate complete macOS, Windows and Linux Release Set before mutation",
    "Reject non-monotonic versions and unhealthy existing feeds before publication",
    "Inspect all immutable R2 release prefixes",
    "Upload all immutable R2 releases",
    "Verify all immutable releases and commit the Release Set",
    "Create one GitHub draft for the complete release set",
    "Upload all target asset sets to the draft",
    "Verify all target asset sets before publication",
    "Snapshot current mutable Stable state",
    "Stage non-pointer latest payloads for all platforms",
    "Publish the verified complete GitHub Release",
    "Commit all Stable pointer sets and catalogs",
    "Clean stale mutable files for all platforms",
    "Verify complete public Stable transaction",
    "Commit the verified release set to the website",
    "Roll back all mutable target states after an incomplete commit",
  ], "atomic Stable publication");
  inspectPinnedActions(workflowSource, errors);
  return errors;
}

export function inspectReleasePublisherWorkflow(workflowSource) {
  workflowSource = normalizeNewlines(workflowSource);
  const errors = inspectSource(workflowSource, "release publisher workflow");
  if (errors.length > 0) return errors;
  requireSnippets(workflowSource, errors, [
    ["group: desktop-release-publish", "all release channels must share one publication lock"],
    ["target_id:", "the canonical publisher must receive the target identity"],
    ["append_github_assets:", "the canonical publisher must expose additive target publication"],
    ["preflight:", "the publisher must expose a read-only distribution preflight job"],
    ["R2_BUCKET: puppyone-desktop-internal", "Internal publisher must use the private bucket"],
    ["environment: desktop-internal-read", "preflight must use read-only authorization"],
    ["secrets.R2_INTERNAL_ACCESS_KEY_ID", "Internal publisher must have separate credentials"],
    ["needs: preflight", "publication authority must wait for the distribution preflight"],
    ["name: desktop-internal", "publishing secrets must be environment-scoped"],
    ["BUNDLE_DIRECTORY: ${{ github.workspace }}/artifacts/desktop-release-bundle", "the publisher must use an absolute release bundle path"],
    ["node-version: 22", "the publisher must pin the supported Node.js runtime"],
    ["Download build-once release bundle", "the publisher must consume the build-once artifact"],
    ["Reject non-monotonic release version before publication", "the publisher must reject a release that does not advance immutable history"],
    ["Verify latest pointer remains at published history head", "the publisher must prove latest is not behind release history after mutation"],
    ["verify-desktop-release-version.mjs", "the publisher must use the canonical release version verifier"],
    ["release.json is the commit marker", "R2 publication must use an explicit commit marker"],
    ["--draft", "GitHub releases must be created as drafts"],
    ["Verify GitHub asset digests before publication", "GitHub asset digests must be checked before publication"],
    ["Append verified target binaries to existing GitHub Release", "companion target assets must be appended through a verified stage"],
    ["m.r2.catalogKey", "Windows releases must consume their independent catalog coordinate from verified metadata"],
    ["Verify GitHub release is still a draft", "the Internal GitHub draft must be reverified"],
    ["Verify every immutable R2 object by SHA-256", "every R2 versioned object must be content-verified"],
    ["Validate remote tag ownership", "an existing Git tag must resolve to the bundled commit"],
    ["Publish latest release pointer", "the latest channel must expose a machine-readable pointer"],
    ["desktop/internal/catalog/releases.json", "Internal releases must use a separate restricted catalog"],
    ["--max-redirs 0", "authenticated Internal verification must reject redirects"],
    ["Verify private pointers and catalog", "mutable public metadata must be verified after publication"],
    ["Clean stale mutable release files", "stale latest files must be removed only after the new release is public"],
  ]);
  requireStageSnippet(workflowSource, errors, "Inspect GitHub Release state",
    'if [ "${DRAFT}" != "true" ];', "Internal must reject existing public releases");
  forbidSnippets(workflowSource, errors, [
    ["-F draft=false", "Internal cannot publish a public GitHub release"],
    ["desktop/stable/", "Internal cannot access Stable coordinates"],
    ["desktop/catalog/releases.json", "Internal cannot write public history"],
    ["secrets.R2_ACCESS_KEY_ID", "Internal cannot have a Stable key"],
    ["secrets: inherit", "Internal cannot inherit publisher credentials"],
    ["--delete", "latest promotion must not delete working payloads before the new release is committed"],
    ["--clobber", "companion target publication must never overwrite an existing GitHub asset"],
    ["AWS_ACCESS_KEY_ID: ${{ secrets.R2_INTERNAL_ACCESS_KEY_ID }}\n      AWS_SECRET", "R2 credentials must not be job-global"],
  ]);
  requireStageSnippet(workflowSource, errors, "Verify GitHub release is still a draft",
    "--expect-draft true", "Internal release must remain a draft after verification");
  requireJobSnippet(
    workflowSource,
    errors,
    "preflight",
    "permissions:\n      contents: read",
    "the distribution preflight must override publication authority with a read-only token",
  );
  forbidJobSnippet(
    workflowSource,
    errors,
    "preflight",
    "${{ secrets.R2_",
    "the distribution preflight must not receive deployment secrets",
  );
  assertOrder(workflowSource, errors, [
    "Reject non-monotonic release version before publication",
    "Validate release bundle and caller contract",
    "Validate publishing credentials and tools",
    "Inspect immutable R2 release state",
    "Upload immutable R2 release",
    "Verify every immutable R2 object by SHA-256",
    "Validate remote tag ownership",
    "Create GitHub draft release with identical assets",
    "Verify GitHub asset digests before publication",
    "Verify GitHub release is still a draft",
    "Promote mutable R2 latest files",
    "Verify mutable latest payloads by SHA-256",
    "Publish latest release pointer",
    "Merge immutable release into catalog",
    "Publish release catalog",
    "Verify private pointers and catalog",
    "Verify latest pointer remains at published history head",
    "Clean stale mutable release files",
  ], "canonical publication");
  inspectPinnedActions(workflowSource, errors);
  return errors;
}

export function inspectLegacyArchiveWorkflow(workflowSource) {
  workflowSource = normalizeNewlines(workflowSource);
  const errors = inspectSource(workflowSource, "legacy archive workflow");
  if (errors.length > 0) return errors;
  requireSnippets(workflowSource, errors, [
    ["delete_root_objects:", "root deletion must require an explicit workflow input"],
    ["repair_partial_backfills:", "partial backfill repair must require an explicit workflow input"],
    ["default: false", "root deletion must be disabled by default"],
    ["group: desktop-release-publish", "archive catalog updates must share the global publication lock"],
    ["name: desktop-internal", "archive credentials must use a deployment environment"],
    ["node-version: 22", "the archive workflow must pin the supported Node.js runtime"],
    ["--provenance backfill", "GitHub-backed history must be marked as a backfill"],
    ["--provenance archive", "provenance-free root artifacts must be marked as archives"],
    ["Verify every backfilled R2 object by SHA-256", "all historical R2 copies must be content-verified"],
    ["Attach and verify metadata on historical GitHub Releases", "GitHub history must receive the same release metadata as R2"],
    ["Merge release history into channel-specific catalogs", "all historical releases must appear in their channel-appropriate catalogs"],
    ["Publish and verify channel-specific release catalogs", "all historical catalogs must be content-verified after publication"],
    ["Repair explicitly authorized partial R2 backfills", "uncommitted historical prefixes must have an explicit repair stage"],
    ["inputs.repair_partial_backfills", "partial backfill repair must be explicitly gated"],
    ["Refusing to delete object outside", "partial backfill repair must enforce its prefix boundary"],
    ["if: ${{ inputs.delete_root_objects }}", "root deletion must be explicitly gated"],
  ]);
  assertOrder(workflowSource, errors, [
    "Build verified bundles from canonical GitHub Releases",
    "Download original root objects",
    "Create honest legacy archive metadata",
    "Repair explicitly authorized partial R2 backfills",
    "Backfill immutable GitHub releases into R2",
    "Upload immutable legacy archives",
    "Verify every backfilled R2 object by SHA-256",
    "Attach and verify metadata on historical GitHub Releases",
    "Merge release history into channel-specific catalogs",
    "Publish and verify channel-specific release catalogs",
    "Delete verified root objects",
  ], "release history backfill");
  inspectPinnedActions(workflowSource, errors);
  return errors;
}

export function inspectUpdateFeedMonitorWorkflow(workflowSource) {
  workflowSource = normalizeNewlines(workflowSource);
  const errors = inspectSource(workflowSource, "Stable update feed monitor workflow");
  if (errors.length > 0) return errors;
  requireSnippets(workflowSource, errors, [
    ["schedule:", "the Stable update feed monitor must run on a schedule"],
    ["cron: \"17 */6 * * *\"", "the Stable update feed monitor must run at least every six hours"],
    ["workflow_dispatch:", "the Stable update feed monitor must support an operator-triggered check"],
    ["permissions:\n  contents: read", "the Stable update feed monitor must use a read-only token"],
    ["group: desktop-stable-update-feed-monitor", "update feed checks must use a dedicated concurrency group"],
    ["cancel-in-progress: true", "a newer update feed check must replace a stale monitor run"],
    ["node-version: 22", "the Stable update feed monitor must use the supported Node.js runtime"],
    ["Verify every shipped Stable update feed", "the monitor must validate every registered compatibility endpoint"],
    ["node scripts/verify-desktop-stable-update-feed.mjs", "the monitor must use the canonical update-feed verifier"],
    ["Verify Stable latest is the published history head", "the monitor must detect a latest pointer rollback"],
    ["Verify required Windows Stable feed", "the monitor must continuously verify the required Windows feed"],
    ["verify-desktop-windows-update-feed.mjs", "the monitor must use the Windows updater contract verifier"],
    ["--require-latest-history-head", "the monitor must compare latest against immutable release history"],
    ["verify-desktop-release-version.mjs", "the monitor must use the canonical release version verifier"],
    ["if: ${{ always() }}", "the monitor must summarize both healthy and failed checks"],
    ["https://updates.puppyone.ai/desktop/stable/mac/latest/stable-mac.yml", "the monitor summary must identify the machine update contract"],
    ["https://downloads.puppyone.ai/desktop/stable/mac/latest/latest.json", "the monitor summary must identify the public release pointer"],
    ["https://updates.puppyone.ai/desktop/stable/windows/x64/nsis/latest/stable.yml", "the monitor summary must identify the Windows machine update contract"],
  ]);
  forbidSnippets(workflowSource, errors, [
    ["contents: write", "the Stable update feed monitor must not receive repository write permission"],
    ["id-token: write", "the Stable update feed monitor must not receive an OIDC publication token"],
    ["${{ secrets.", "the Stable update feed monitor must not receive deployment secrets"],
    ["state=not-published", "the shipped Windows feed must never be treated as optional"],
  ]);
  inspectPinnedActions(workflowSource, errors);
  return errors;
}

function inspectSource(source, label) {
  return typeof source === "string" && source.trim().length > 0 ? [] : [`the ${label} is missing or empty`];
}

function normalizeNewlines(source) {
  return typeof source === "string" ? source.replace(/\r\n?/g, "\n") : source;
}

function requireSnippets(source, errors, requirements) {
  for (const [snippet, error] of requirements) {
    if (!source.includes(snippet)) errors.push(error);
  }
}

function requireOccurrences(source, errors, snippet, expectedCount, error) {
  const actualCount = source.split(snippet).length - 1;
  if (actualCount !== expectedCount) errors.push(error);
}

function forbidSnippets(source, errors, requirements) {
  for (const [snippet, error] of requirements) {
    if (source.includes(snippet)) errors.push(error);
  }
}

function assertOrder(source, errors, stages, label) {
  let previousIndex = -1;
  for (const stage of stages) {
    const currentIndex = source.indexOf(`- name: ${stage}`);
    if (currentIndex < 0) {
      errors.push(`the ${label} is missing the "${stage}" stage`);
      continue;
    }
    if (currentIndex <= previousIndex) errors.push(`the ${label} must run "${stage}" after its preceding stage`);
    previousIndex = Math.max(previousIndex, currentIndex);
  }
}

function requireStageSnippet(source, errors, stageName, snippet, error) {
  const stageStart = source.indexOf(`- name: ${stageName}`);
  if (stageStart < 0) {
    errors.push(`the workflow is missing the "${stageName}" stage`);
    return;
  }
  const nextStage = source.indexOf("\n      - name:", stageStart + 1);
  const stageSource = source.slice(stageStart, nextStage < 0 ? undefined : nextStage);
  if (!stageSource.includes(snippet)) errors.push(error);
}

// Only the reusable publisher calls may bind R2 keys. The keys never
// belong to a builder, an attestation job, or a workflow-wide env block.
function inspectPublisherBindings(source, errors, jobs, prefix) {
  for (const name of jobs) {
    const job = getJobSource(source, name) ?? "";
    let remaining = job;
    for (const suffix of ["ACCESS_KEY_ID", "SECRET_ACCESS_KEY"]) {
      const key = prefix + suffix;
      const binding = "      " + key + ": ${{ secrets." + key + " }}";
      if (!job.split("\n").includes(binding)) errors.push(name + " must explicitly bind " + key);
      remaining = remaining.replace(binding, "");
    }
    source = source.replace(job, () => remaining);
  }
  if (/\bR2_(?:INTERNAL_)?(?:ACCESS_KEY_ID|SECRET_ACCESS_KEY)\b|secrets:\s*inherit/.test(source)) {
    errors.push("R2 deployment credentials are restricted to explicit publisher bindings");
  }
}

function requireJobSnippet(source, errors, jobName, snippet, error) {
  const jobSource = getJobSource(source, jobName);
  if (jobSource == null || !jobSource.includes(snippet)) errors.push(error);
}

function forbidJobSnippet(source, errors, jobName, snippet, error) {
  const jobSource = getJobSource(source, jobName);
  if (jobSource != null && jobSource.includes(snippet)) errors.push(error);
}

function getJobSource(source, jobName) {
  const jobPattern = /^  ([A-Za-z0-9_-]+):\s*$/gm;
  const jobs = Array.from(source.matchAll(jobPattern));
  const jobIndex = jobs.findIndex((match) => match[1] === jobName);
  if (jobIndex < 0) return null;
  return source.slice(jobs[jobIndex].index, jobs[jobIndex + 1]?.index);
}

function inspectPinnedActions(source, errors) {
  const unpinned = source.match(UNPINNED_ACTION_PATTERN) ?? [];
  if (unpinned.length > 0) errors.push(`GitHub-owned actions must be pinned to full commit SHAs: ${unpinned.join(", ")}`);
  if (source.includes("uses: actions/") && !(source.match(PINNED_ACTION_PATTERN) ?? []).length) {
    errors.push("the workflow does not contain a verifiably pinned GitHub-owned action");
  }
}
