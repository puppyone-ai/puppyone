/**
 * Resolve the upload policy from the server, falling back to the local
 * mirror.
 *
 * The limits are owned by PuppyOne Cloud
 * (``backend/src/ingest/policy/upload_policy.py``) and published on the
 * scoped-filesystem capability document at ``GET /ap-fs/semantics`` under
 * ``upload_policy``. This module prefers that document so a server-side
 * limit change takes effect without a CLI release.
 *
 * The bundled constants in ``upload-policy.js`` remain as an offline
 * fallback: a preflight cannot run without limits, and the CLI must still
 * work against an older server or a dropped connection. Enforcement is
 * always server-side, so a stale local fallback degrades the preflight
 * message, never the guarantee.
 */

import {
  DEFAULT_BLOCKLIST_SEGMENTS,
  PER_FILE_MAX_BYTES,
  PER_BATCH_MAX_FILES,
  PER_BATCH_MAX_BYTES,
  PREFLIGHT_FILE_THRESHOLD,
  PREFLIGHT_BYTES_THRESHOLD,
} from "./upload-policy.js";

/** Highest ``upload_policy.version`` this client understands. */
export const SUPPORTED_UPLOAD_POLICY_VERSION = 1;

export const LOCAL_UPLOAD_POLICY = Object.freeze({
  source: "local",
  version: SUPPORTED_UPLOAD_POLICY_VERSION,
  perFileMaxBytes: PER_FILE_MAX_BYTES,
  perBatchMaxFiles: PER_BATCH_MAX_FILES,
  perBatchMaxBytes: PER_BATCH_MAX_BYTES,
  preflightFileThreshold: PREFLIGHT_FILE_THRESHOLD,
  preflightBytesThreshold: PREFLIGHT_BYTES_THRESHOLD,
  blocklistSegments: Object.freeze([...DEFAULT_BLOCKLIST_SEGMENTS].sort()),
});

function positiveInteger(value) {
  return Number.isInteger(value) && value > 0 ? value : null;
}

/**
 * Normalize a server ``upload_policy`` block.
 *
 * Returns ``null`` when the document is absent, carries a version this
 * client does not understand, or is missing/!invalid in any limit. A
 * partially trusted policy is worse than the local fallback, so this is
 * all-or-nothing.
 */
export function normalizeUploadPolicy(raw) {
  if (!raw || typeof raw !== "object") return null;

  const version = positiveInteger(raw.version);
  if (version === null || version > SUPPORTED_UPLOAD_POLICY_VERSION) return null;

  const limits = {
    perFileMaxBytes: positiveInteger(raw.per_file_max_bytes),
    perBatchMaxFiles: positiveInteger(raw.per_batch_max_files),
    perBatchMaxBytes: positiveInteger(raw.per_batch_max_bytes),
    preflightFileThreshold: positiveInteger(raw.preflight_file_threshold),
    preflightBytesThreshold: positiveInteger(raw.preflight_bytes_threshold),
  };
  if (Object.values(limits).some((value) => value === null)) return null;

  const segments = Array.isArray(raw.blocklist_segments)
    ? raw.blocklist_segments.filter((s) => typeof s === "string" && s.length > 0)
    : null;
  if (!segments || segments.length === 0) return null;

  return Object.freeze({
    source: "server",
    version,
    ...limits,
    blocklistSegments: Object.freeze([...new Set(segments)].sort()),
  });
}

/**
 * Fetch and normalize the policy, or return the local fallback.
 *
 * Never throws: an unreachable or older server must not block an upload
 * that the server itself will validate anyway.
 */
export async function resolveUploadPolicy(client, { onFallback } = {}) {
  let raw;
  try {
    const semantics = await client.get("/ap-fs/semantics");
    raw = semantics?.upload_policy;
  } catch (error) {
    onFallback?.({ reason: "unreachable", error });
    return LOCAL_UPLOAD_POLICY;
  }

  const resolved = normalizeUploadPolicy(raw);
  if (resolved) return resolved;

  onFallback?.({
    reason: raw === undefined ? "unpublished" : "unsupported",
    received: raw,
  });
  return LOCAL_UPLOAD_POLICY;
}

/** Blocklist lookup against a resolved policy, mirroring segment-exact matching. */
export function policyBlockedSegment(policy, relativePath) {
  const segments = new Set(policy.blocklistSegments);
  for (const segment of String(relativePath || "").split("/")) {
    if (segment && segments.has(segment)) return segment;
  }
  return null;
}
