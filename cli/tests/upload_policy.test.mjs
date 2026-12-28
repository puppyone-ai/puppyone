import assert from "node:assert/strict";

import {
  DEFAULT_BLOCKLIST_SEGMENTS,
  PER_FILE_MAX_BYTES,
  PER_BATCH_MAX_FILES,
  PER_BATCH_MAX_BYTES,
  PREFLIGHT_FILE_THRESHOLD,
  PREFLIGHT_BYTES_THRESHOLD,
  isBlockedSegment,
  pathBlockedSegment,
  isDotfilePath,
  parseIgnoreLine,
  parseIgnoreText,
  matchesIgnoreRules,
  evaluateFile,
  applyPolicy,
} from "../src/commands/fs/lib/upload-policy.js";

// ── Cross-repository constant guard ────────────────────────────────
//
// This module is a mirror. The source of truth is
// `backend/src/ingest/policy/upload_policy.py` in puppyone-ai/puppyone-cloud,
// with a second mirror at `frontend/lib/uploadPolicy.ts`.
//
// The Cloud repository enforces three-way parity in
// `backend/tests/ingest/test_upload_policy.py`, but that test only runs in
// that repository's CI and skips when this package is not resolvable. These
// literals pin the values here too, so drift is caught by whichever
// repository changes first. Update this block and both Cloud mirrors in the
// same change.
{
  assert.equal(PER_FILE_MAX_BYTES, 100 * 1024 * 1024, "PER_FILE_MAX_BYTES drift");
  assert.equal(PER_BATCH_MAX_FILES, 5000, "PER_BATCH_MAX_FILES drift");
  assert.equal(PER_BATCH_MAX_BYTES, 1024 * 1024 * 1024, "PER_BATCH_MAX_BYTES drift");
  assert.equal(PREFLIGHT_FILE_THRESHOLD, 50, "PREFLIGHT_FILE_THRESHOLD drift");
  assert.equal(
    PREFLIGHT_BYTES_THRESHOLD,
    100 * 1024 * 1024,
    "PREFLIGHT_BYTES_THRESHOLD drift",
  );

  assert.deepEqual(
    [...DEFAULT_BLOCKLIST_SEGMENTS].sort(),
    [
      ".DS_Store",
      ".cache",
      ".git",
      ".hg",
      ".mypy_cache",
      ".next",
      ".pytest_cache",
      ".svn",
      ".venv",
      "Thumbs.db",
      "__pycache__",
      "build",
      "dist",
      "env",
      "node_modules",
      "target",
      "venv",
    ],
    "blocklist drift against the Cloud source of truth",
  );
}

// ── Blocklist matching is segment-exact, not substring ─────────────
{
  assert.equal(isBlockedSegment(".git"), true);
  assert.equal(isBlockedSegment("node_modules"), true);
  assert.equal(isBlockedSegment("src"), false);
  assert.equal(isBlockedSegment(""), false);

  assert.equal(pathBlockedSegment("a/.git/config"), ".git");
  assert.equal(pathBlockedSegment("node_modules/pkg/index.js"), "node_modules");
  assert.equal(pathBlockedSegment("deep/nested/__pycache__/m.pyc"), "__pycache__");
  assert.equal(pathBlockedSegment("dist/bundle.js"), "dist");
  assert.equal(pathBlockedSegment("src/app.ts"), null);
  // A blocked name appearing as a substring must not match.
  assert.equal(pathBlockedSegment("src/gitignore-helper.ts"), null);
  assert.equal(pathBlockedSegment("my.git.backup/file"), null);
  assert.equal(pathBlockedSegment("predist/a.js"), null);
}

// ── Dotfile detection applies to every segment ─────────────────────
{
  assert.equal(isDotfilePath(".env"), true);
  assert.equal(isDotfilePath("a/.env"), true);
  assert.equal(isDotfilePath("a/.config/b.json"), true);
  assert.equal(isDotfilePath("a/b.json"), false);
  assert.equal(isDotfilePath("a/b.env"), false);
}

// ── Ignore-rule parsing ────────────────────────────────────────────
{
  assert.equal(parseIgnoreLine(""), null);
  assert.equal(parseIgnoreLine("   "), null);
  assert.equal(parseIgnoreLine("# comment"), null);
  assert.equal(parseIgnoreLine("!"), null, "a bare negation has no pattern");
  assert.equal(parseIgnoreLine("/"), null, "a bare directory marker has no pattern");

  assert.deepEqual(parseIgnoreLine("*.log"), {
    pattern: "*.log",
    negate: false,
    dirOnly: false,
  });
  assert.deepEqual(parseIgnoreLine("!keep.log"), {
    pattern: "keep.log",
    negate: true,
    dirOnly: false,
  });
  assert.deepEqual(parseIgnoreLine("build/"), {
    pattern: "build",
    negate: false,
    dirOnly: true,
  });
  assert.deepEqual(parseIgnoreLine("  *.tmp  "), {
    pattern: "*.tmp",
    negate: false,
    dirOnly: false,
  });

  const rules = parseIgnoreText(
    ["# header", "", "*.log", "build/", "!build/keep.txt"].join("\n"),
  );
  assert.equal(rules.length, 3, "comments and blank lines must be dropped");
  assert.equal(rules[2].negate, true, "document order must be preserved");
}

// ── Ignore matching: later rules win, so negation can re-include ───
{
  const rules = parseIgnoreText(["*.log", "!keep.log"].join("\n"));
  assert.equal(matchesIgnoreRules("debug.log", rules), true);
  assert.equal(matchesIgnoreRules("keep.log", rules), false, "negation must win");
  assert.equal(matchesIgnoreRules("src/app.ts", rules), false);

  // Reversing the order means the broad rule wins again.
  const reversed = parseIgnoreText(["!keep.log", "*.log"].join("\n"));
  assert.equal(matchesIgnoreRules("keep.log", reversed), true);

  assert.equal(matchesIgnoreRules("anything", []), false, "no rules means no match");
}

// ── evaluateFile stage order ───────────────────────────────────────
// Size is checked first, then blocklist, then ignore rules, then the
// hidden-file policy. The order is observable through `reason`.
{
  const rules = parseIgnoreText("*.log\n");

  const tooLarge = evaluateFile("src/big.bin", PER_FILE_MAX_BYTES + 1, rules);
  assert.deepEqual(tooLarge, { accept: false, reason: "too_large" });

  // Size precedes the blocklist: an oversized file inside `.git/` is
  // reported as too_large, not as a blocklist hit.
  assert.equal(
    evaluateFile(".git/big.pack", PER_FILE_MAX_BYTES + 1, rules).reason,
    "too_large",
  );

  const blocked = evaluateFile(".git/config", 10, rules);
  assert.equal(blocked.accept, false);
  assert.equal(blocked.reason, "blocklist:.git");

  const ignored = evaluateFile("debug.log", 10, rules);
  assert.deepEqual(ignored, { accept: false, reason: "gitignore" });

  const hidden = evaluateFile(".env", 10, rules);
  assert.deepEqual(hidden, { accept: false, reason: "hidden" });

  assert.deepEqual(evaluateFile("src/app.ts", 10, rules), {
    accept: true,
    reason: "ok",
  });

  // Exactly at the cap is accepted.
  assert.equal(evaluateFile("src/big.bin", PER_FILE_MAX_BYTES, rules).accept, true);
}

// ── evaluateFile option overrides ──────────────────────────────────
{
  const rules = parseIgnoreText("*.log\n");

  assert.equal(evaluateFile(".env", 10, rules, { includeHidden: true }).accept, true);
  assert.equal(
    evaluateFile("debug.log", 10, rules, { includeIgnored: true }).accept,
    true,
  );
  assert.equal(
    evaluateFile(".git/config", 10, rules, { includeBlocklist: true }).accept,
    false,
    "a blocklisted dotfile directory is still hidden",
  );
  assert.equal(
    evaluateFile("node_modules/pkg/index.js", 10, rules, {
      includeBlocklist: true,
    }).accept,
    true,
    "includeBlocklist re-admits a non-hidden blocklisted path",
  );

  // Size is never overridable.
  for (const options of [
    { includeHidden: true },
    { includeIgnored: true },
    { includeBlocklist: true },
  ]) {
    assert.equal(
      evaluateFile("big.bin", PER_FILE_MAX_BYTES + 1, rules, options).accept,
      false,
      "the per-file size cap must not be overridable",
    );
  }

  // `extraRules` are appended to the supplied rules.
  assert.equal(
    evaluateFile("notes.txt", 10, [], {
      extraRules: parseIgnoreText("*.txt\n"),
    }).reason,
    "gitignore",
  );
}

// ── applyPolicy partitions entries and counts reasons ──────────────
{
  const result = applyPolicy(
    [
      { relativePath: "src/app.ts", sizeBytes: 10 },
      { relativePath: "src/util.ts", sizeBytes: 20 },
      { relativePath: ".git/config", sizeBytes: 10 },
      { relativePath: "debug.log", sizeBytes: 10 },
      { relativePath: ".env", sizeBytes: 10 },
      { relativePath: "huge.bin", sizeBytes: PER_FILE_MAX_BYTES + 1 },
    ],
    { rules: parseIgnoreText("*.log\n") },
  );

  assert.deepEqual(
    result.accepted.map((entry) => entry.relativePath),
    ["src/app.ts", "src/util.ts"],
  );
  assert.equal(result.totalAcceptedBytes, 30, "only accepted bytes are summed");
  assert.deepEqual(result.reasonCounts, {
    blocklist: 1,
    gitignore: 1,
    hidden: 1,
    tooLarge: 1,
  });
  assert.deepEqual(
    result.skipped.map((item) => item.reason).sort(),
    ["blocklist:.git", "gitignore", "hidden", "too_large"],
  );
  // Skipped items retain the original entry for reporting.
  assert.equal(result.skipped[0].entry.relativePath, ".git/config");
}

// ── applyPolicy on an empty batch is inert ─────────────────────────
{
  const result = applyPolicy([]);
  assert.deepEqual(result.accepted, []);
  assert.deepEqual(result.skipped, []);
  assert.equal(result.totalAcceptedBytes, 0);
  assert.equal(result.shouldConfirm, false);
}

// ── shouldConfirm thresholds ───────────────────────────────────────
{
  const clean = (count, sizeBytes = 1) =>
    Array.from({ length: count }, (_, i) => ({
      relativePath: `f${i}.txt`,
      sizeBytes,
    }));

  // Any skip asks for confirmation, however small the batch.
  assert.equal(
    applyPolicy([{ relativePath: ".git/config", sizeBytes: 1 }]).shouldConfirm,
    true,
  );

  // One file below the file threshold and below the byte threshold.
  assert.equal(applyPolicy(clean(PREFLIGHT_FILE_THRESHOLD - 1)).shouldConfirm, false);
  // Exactly at the file threshold confirms.
  assert.equal(applyPolicy(clean(PREFLIGHT_FILE_THRESHOLD)).shouldConfirm, true);
  // Exactly at the byte threshold confirms, even with a single file.
  assert.equal(
    applyPolicy(clean(1, PREFLIGHT_BYTES_THRESHOLD)).shouldConfirm,
    true,
  );
}

console.log("upload policy contract: ok");
