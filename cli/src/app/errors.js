import { DOWNLOAD_URL } from "./contract.js";

/** Exit codes say who has to act: PuppyOne (1), the caller (2), the user (3), or nobody can (4). */
const EXIT_CODES = Object.freeze({
  LAUNCH_FAILED: 1,
  APP_TIMEOUT: 1,
  APP_ERROR: 1,
  USAGE: 2,
  COMMAND_REMOVED: 2,
  APP_NOT_INSTALLED: 3,
  APP_UPDATE_REQUIRED: 3,
  CLI_UPDATE_REQUIRED: 3,
  PLATFORM_UNSUPPORTED: 3,
  PATH_NOT_FOUND: 4,
  NOT_A_FILE_OR_FOLDER: 4,
  UNSUPPORTED_TYPE: 4,
  FILE_TOO_LARGE: 4,
  OPEN_FAILED: 4,
});

export class CliError extends Error {
  constructor(code, message, { hint = null, url = null, path = null } = {}) {
    super(message);
    this.name = "CliError";
    this.code = code;
    this.hint = hint;
    this.url = url;
    this.path = path;
  }

  get exitCode() {
    return EXIT_CODES[this.code] ?? 1;
  }
}

export function exitCodeFor(code) {
  return EXIT_CODES[code] ?? 1;
}

const UPDATE_HINT = `Use PuppyOne > Check for Updates…, or download the latest version from ${DOWNLOAD_URL}`;
const TYPES_HINT = "It opens Markdown, CSV and HTML files, and folders.";

export const errors = Object.freeze({
  usage: (message) => new CliError("USAGE", message, { hint: "Run `puppyone open --help`." }),
  appNotInstalled: () => new CliError("APP_NOT_INSTALLED", "PuppyOne is not installed.", {
    hint: `Download it from ${DOWNLOAD_URL}`,
    url: DOWNLOAD_URL,
  }),
  appUpdateRequired: (app) => new CliError(
    "APP_UPDATE_REQUIRED",
    `PuppyOne ${app?.version ?? ""}`.trim() + " can't open files from the command line.",
    { hint: UPDATE_HINT, url: DOWNLOAD_URL },
  ),
  cliUpdateRequired: () => new CliError("CLI_UPDATE_REQUIRED", "This PuppyOne needs a newer PuppyOne CLI.", {
    hint: "Run `npm install --global puppyone@latest`.",
  }),
  platformUnsupported: (platform) => new CliError(
    "PLATFORM_UNSUPPORTED",
    `Opening PuppyOne from the command line is not available on ${platform}.`,
    { hint: "Inside a PuppyOne terminal it works on any platform. `puppyone cloud ...` works everywhere." },
  ),
  pathNotFound: (shown, path) => new CliError("PATH_NOT_FOUND", `${shown} does not exist.`, { path }),
  notAFileOrFolder: (shown, path) => new CliError("NOT_A_FILE_OR_FOLDER", `${shown} is not a file or folder.`, { path }),
  unsupportedType: (shown, path) => new CliError("UNSUPPORTED_TYPE", `PuppyOne can't open ${shown}.`, { hint: TYPES_HINT, path }),
  fileTooLarge: (shown, path, maxBytes) => new CliError("FILE_TOO_LARGE", `${shown} is too large for PuppyOne.`, {
    hint: `PuppyOne opens files up to ${formatSize(maxBytes)}.`,
    path,
  }),
  launchFailed: (detail) => new CliError("LAUNCH_FAILED", `macOS could not start PuppyOne${detail ? `: ${detail}` : "."}`, {
    hint: `Reinstall PuppyOne from ${DOWNLOAD_URL} if this keeps happening.`,
    url: DOWNLOAD_URL,
  }),
  appTimeout: () => new CliError("APP_TIMEOUT", "PuppyOne did not answer in time.", { hint: "Try again." }),
  appError: (detail) => new CliError("APP_ERROR", `PuppyOne sent an answer this CLI does not understand${detail ? `: ${detail}` : "."}`, {
    hint: "Update PuppyOne and the CLI, then try again.",
  }),
});

/** A per-path rejection from PuppyOne, in the CLI's words where it has them. */
export function rejectionError(code, shown, path, maxBytes, message) {
  if (code === "PATH_NOT_FOUND") return errors.pathNotFound(shown, path);
  if (code === "NOT_A_FILE_OR_FOLDER") return errors.notAFileOrFolder(shown, path);
  if (code === "UNSUPPORTED_TYPE") return errors.unsupportedType(shown, path);
  if (code === "FILE_TOO_LARGE") return errors.fileTooLarge(shown, path, maxBytes);
  return new CliError("OPEN_FAILED", message || `PuppyOne could not open ${shown}.`, { path });
}

export function formatSize(bytes) {
  if (!Number.isFinite(bytes) || bytes <= 0) return "its size limit";
  if (bytes >= 1024 * 1024 && bytes % (1024 * 1024) === 0) return `${bytes / (1024 * 1024)} MB`;
  if (bytes >= 1024 && bytes % 1024 === 0) return `${bytes / 1024} KB`;
  return `${bytes} bytes`;
}
