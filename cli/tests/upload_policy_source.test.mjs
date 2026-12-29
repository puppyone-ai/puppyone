import assert from "node:assert/strict";

import {
  LOCAL_UPLOAD_POLICY,
  SUPPORTED_UPLOAD_POLICY_VERSION,
  normalizeUploadPolicy,
  policyBlockedSegment,
  resolveUploadPolicy,
} from "../src/commands/fs/lib/upload-policy-source.js";
import {
  DEFAULT_BLOCKLIST_SEGMENTS,
  PER_FILE_MAX_BYTES,
} from "../src/commands/fs/lib/upload-policy.js";

// A well-formed server document, matching `upload_policy_document()` in
// puppyone-cloud backend/src/version_engine/scoped_fs/capabilities.py.
const serverPolicy = {
  version: 1,
  per_file_max_bytes: 200 * 1024 * 1024,
  per_batch_max_files: 7000,
  per_batch_max_bytes: 2 * 1024 * 1024 * 1024,
  preflight_file_threshold: 25,
  preflight_bytes_threshold: 50 * 1024 * 1024,
  blocklist_segments: ["node_modules", ".git", "dist"],
  notes: ["Limits are enforced server-side; a client preflight is a courtesy."],
};

function stubClient(handler) {
  return { get: async (path) => handler(path) };
}

// ── The local fallback mirrors the bundled constants ───────────────
{
  assert.equal(LOCAL_UPLOAD_POLICY.source, "local");
  assert.equal(LOCAL_UPLOAD_POLICY.perFileMaxBytes, PER_FILE_MAX_BYTES);
  assert.deepEqual(
    LOCAL_UPLOAD_POLICY.blocklistSegments,
    [...DEFAULT_BLOCKLIST_SEGMENTS].sort(),
  );
  // Frozen so a caller cannot mutate the shared fallback.
  assert.throws(() => {
    LOCAL_UPLOAD_POLICY.perFileMaxBytes = 1;
  }, TypeError);
}

// ── A valid server document is adopted verbatim ────────────────────
{
  const policy = normalizeUploadPolicy(serverPolicy);
  assert.ok(policy);
  assert.equal(policy.source, "server");
  assert.equal(policy.version, 1);
  assert.equal(policy.perFileMaxBytes, 200 * 1024 * 1024);
  assert.equal(policy.perBatchMaxFiles, 7000);
  assert.equal(policy.perBatchMaxBytes, 2 * 1024 * 1024 * 1024);
  assert.equal(policy.preflightFileThreshold, 25);
  assert.equal(policy.preflightBytesThreshold, 50 * 1024 * 1024);
  // Segments are de-duplicated and sorted for stable rendering.
  assert.deepEqual(policy.blocklistSegments, [".git", "dist", "node_modules"]);
}

{
  const policy = normalizeUploadPolicy({
    ...serverPolicy,
    blocklist_segments: ["dist", "dist", ".git"],
  });
  assert.deepEqual(policy.blocklistSegments, [".git", "dist"]);
}

// ── Version gating ─────────────────────────────────────────────────
{
  // A newer policy than this client understands is rejected outright
  // rather than partially applied.
  assert.equal(
    normalizeUploadPolicy({
      ...serverPolicy,
      version: SUPPORTED_UPLOAD_POLICY_VERSION + 1,
    }),
    null,
  );
  for (const version of [0, -1, 1.5, "1", null, undefined]) {
    assert.equal(
      normalizeUploadPolicy({ ...serverPolicy, version }),
      null,
      `version ${JSON.stringify(version)} must be rejected`,
    );
  }
}

// ── Malformed documents are rejected all-or-nothing ────────────────
{
  for (const input of [null, undefined, 0, "", "policy", [], true]) {
    assert.equal(normalizeUploadPolicy(input), null);
  }

  const numericFields = [
    "per_file_max_bytes",
    "per_batch_max_files",
    "per_batch_max_bytes",
    "preflight_file_threshold",
    "preflight_bytes_threshold",
  ];
  for (const field of numericFields) {
    for (const bad of [0, -1, 1.5, "100", null, undefined, Number.NaN]) {
      assert.equal(
        normalizeUploadPolicy({ ...serverPolicy, [field]: bad }),
        null,
        `${field}=${JSON.stringify(bad)} must invalidate the whole policy`,
      );
    }
  }

  for (const bad of [[], ["", ""], "node_modules", null, undefined, [1, 2]]) {
    assert.equal(
      normalizeUploadPolicy({ ...serverPolicy, blocklist_segments: bad }),
      null,
      `blocklist_segments=${JSON.stringify(bad)} must invalidate the policy`,
    );
  }
}

// ── Unknown extra keys are ignored, not rejected ───────────────────
// The server may add fields; an older CLI must keep working.
{
  const policy = normalizeUploadPolicy({
    ...serverPolicy,
    future_field: { nested: true },
    notes: ["anything"],
  });
  assert.ok(policy);
  assert.equal(policy.perBatchMaxFiles, 7000);
  assert.equal("future_field" in policy, false);
}

// ── resolveUploadPolicy prefers the server ─────────────────────────
{
  const requested = [];
  const policy = await resolveUploadPolicy(
    stubClient(async (path) => {
      requested.push(path);
      return { upload_policy: serverPolicy };
    }),
  );
  assert.deepEqual(requested, ["/ap-fs/semantics"]);
  assert.equal(policy.source, "server");
  assert.equal(policy.perBatchMaxFiles, 7000);
}

// ── Falls back without throwing when the server is unreachable ─────
{
  const fallbacks = [];
  const policy = await resolveUploadPolicy(
    stubClient(async () => {
      throw new Error("ECONNRESET");
    }),
    { onFallback: (info) => fallbacks.push(info.reason) },
  );
  assert.equal(policy, LOCAL_UPLOAD_POLICY);
  assert.deepEqual(fallbacks, ["unreachable"]);
}

// ── Falls back when the server does not publish the block ──────────
// An older Cloud release has no `upload_policy` on `/ap-fs/semantics`.
{
  const fallbacks = [];
  const policy = await resolveUploadPolicy(
    stubClient(async () => ({ fs_semantics: { summary: "…" }, tools: [] })),
    { onFallback: (info) => fallbacks.push(info.reason) },
  );
  assert.equal(policy, LOCAL_UPLOAD_POLICY);
  assert.deepEqual(fallbacks, ["unpublished"]);
}

// ── Falls back when the published block is unusable ────────────────
{
  const fallbacks = [];
  const policy = await resolveUploadPolicy(
    stubClient(async () => ({ upload_policy: { version: 99 } })),
    { onFallback: (info) => fallbacks.push(info.reason) },
  );
  assert.equal(policy, LOCAL_UPLOAD_POLICY);
  assert.deepEqual(fallbacks, ["unsupported"]);
}

// A missing callback must not break the fallback path.
{
  const policy = await resolveUploadPolicy(
    stubClient(async () => {
      throw new Error("offline");
    }),
  );
  assert.equal(policy, LOCAL_UPLOAD_POLICY);
}

// ── Blocklist matching uses the resolved policy, segment-exact ─────
{
  const policy = normalizeUploadPolicy(serverPolicy);
  assert.equal(policyBlockedSegment(policy, "a/node_modules/b.js"), "node_modules");
  assert.equal(policyBlockedSegment(policy, "dist/bundle.js"), "dist");
  assert.equal(policyBlockedSegment(policy, "src/app.ts"), null);
  assert.equal(policyBlockedSegment(policy, "predist/a.js"), null);
  assert.equal(policyBlockedSegment(policy, "my.git.backup/f"), null);
  assert.equal(policyBlockedSegment(policy, ""), null);
  assert.equal(policyBlockedSegment(policy, null), null);

  // A server that drops a segment immediately relaxes the CLI preflight,
  // which is the whole point of server-delivered policy.
  const relaxed = normalizeUploadPolicy({
    ...serverPolicy,
    blocklist_segments: [".git"],
  });
  assert.equal(policyBlockedSegment(relaxed, "node_modules/x.js"), null);
}

console.log("upload policy source: ok");
