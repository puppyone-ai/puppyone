import { createHash } from "node:crypto";
import path from "node:path";

/**
 * The command-line protocol PuppyOne serves. Keep the published limits and keys
 * consistent with tools/release/bundle.py and the application listener.
 */
export const CLI_PROTOCOL = 1;
export const CLI_LAUNCH_ARGUMENT = "--puppyone-cli-launch";
export const MAX_PATHS = 32;

export const INFO_PLIST_KEYS = Object.freeze({
  protocol: "PuppyOneCliProtocol",
  userDataName: "PuppyOneCliUserDataName",
  openExtensions: "PuppyOneOpenExtensions",
  openMaxBytes: "PuppyOneOpenMaxBytes",
});

export const APP_BUNDLE_NAME = "PuppyOne.app";
export const APP_BUNDLE_ID = "ai.puppyone.desktop";
export const DOWNLOAD_URL = "https://www.puppyone.ai/download";

/** How long PuppyOne has to start listening, and then to answer. */
export const LAUNCH_TIMEOUT_MS = 20_000;
export const REQUEST_TIMEOUT_MS = 20_000;
/** A running PuppyOne answers hello at once; check never waits for a start. */
export const HELLO_TIMEOUT_MS = 2_000;

// sockaddr_un.sun_path is 104 bytes on macOS, including the terminator.
const MAX_SOCKET_PATH_BYTES = 103;

export function macUserDataPath(userDataName, homeDirectory) {
  return path.join(homeDirectory, "Library", "Application Support", userDataName);
}

/** Where PuppyOne listens for one user and one channel. */
export function resolveEndpoint({ userDataPath, uid }) {
  const preferred = path.join(userDataPath, "cli", "control.sock");
  if (Buffer.byteLength(preferred, "utf8") <= MAX_SOCKET_PATH_BYTES) return preferred;
  const identity = createHash("sha256").update(userDataPath).digest("hex").slice(0, 16);
  return path.join("/tmp", `puppyone-cli-${uid}`, `${identity}.sock`);
}
