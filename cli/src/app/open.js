import { stat } from "node:fs/promises";
import { homedir } from "node:os";
import path from "node:path";

import { CLI_PROTOCOL, LAUNCH_TIMEOUT_MS, MAX_PATHS, REQUEST_TIMEOUT_MS } from "./contract.js";
import { sendRequest } from "./control-client.js";
import { defaultApplicationDirectories, findApp } from "./discovery.js";
import { CliError, errors, rejectionError } from "./errors.js";
import { deliver, launchApp, runCommand as defaultRunCommand } from "./launch.js";
import { createOutput } from "./output.js";
import { protocolError, resolveTarget } from "./target.js";

export function openHelp() {
  return `Usage: puppyone open [options] [--] [path...]

Open files and folders in PuppyOne. Without a path, open PuppyOne.

A folder opens its project window, and a Markdown, CSV or HTML file its own
window. Something already open is brought forward instead. Inside a PuppyOne
terminal, the PuppyOne hosting it is used.

Every path is checked first: if one cannot be opened, nothing is. The command
never downloads or installs anything.

Options:
  -b, --background      show the window without bringing PuppyOne forward
  --json                print one JSON document
  -h, --help            display help for command

Exit codes: 0 done, 1 PuppyOne did not finish, 2 wrong usage,
3 install or update needed, 4 a path cannot be opened.
`;
}

export async function runOpen(argv, {
  environment = process.env,
  platform = process.platform,
  homeDirectory = homedir(),
  uid = typeof process.getuid === "function" ? process.getuid() : null,
  applicationDirectories = defaultApplicationDirectories(homeDirectory),
  runCommand = defaultRunCommand,
  send = sendRequest,
  sleep,
  launchTimeoutMs = LAUNCH_TIMEOUT_MS,
  requestTimeoutMs = REQUEST_TIMEOUT_MS,
  workingDirectory = process.cwd(),
  stdout = process.stdout,
  stderr = process.stderr,
} = {}) {
  const output = createOutput({ json: argv.includes("--json"), stdout, stderr });
  try {
    const options = parseOpenArguments(argv);
    if (options.help) {
      stdout.write(openHelp());
      return 0;
    }
    if (options.paths.length === 0) {
      if (platform !== "darwin") throw errors.platformUnsupported(platform);
      const app = await findApp({ environment, applicationDirectories, runCommand });
      if (!app) throw errors.appNotInstalled();
      await launchApp(app.path, { background: options.background, runCommand });
      output.success(["Opened PuppyOne"], { app: { name: app.name, version: app.version, path: app.path } });
      return 0;
    }

    const targets = await inspectTargets(options.paths, workingDirectory);
    const target = await resolveTarget({
      environment, platform, homeDirectory, uid, applicationDirectories, runCommand, send,
    });
    for (const item of targets) precheck(item, target.capabilities);

    const payload = {
      protocol: CLI_PROTOCOL,
      type: "open",
      paths: targets.map((item) => item.absolute),
      activate: !options.background,
    };
    const response = target.launchPath
      ? await deliver({
        endpoint: target.endpoint,
        payload,
        app: { path: target.launchPath },
        background: options.background,
        runCommand,
        launchTimeoutMs,
        requestTimeoutMs,
        send,
        ...(sleep ? { sleep } : {}),
      })
      : await send(target.endpoint, payload, { timeoutMs: requestTimeoutMs });
    return report(response, { targets, target, options, output });
  } catch (error) {
    if (!(error instanceof CliError)) throw error;
    output.failure(error);
    return error.exitCode;
  }
}

function parseOpenArguments(argv) {
  const options = { background: false, help: false, json: false, paths: [] };
  let positionalOnly = false;
  for (const argument of argv) {
    if (positionalOnly) options.paths.push(argument);
    else if (argument === "--") positionalOnly = true;
    else if (argument === "-h" || argument === "--help") options.help = true;
    else if (argument === "-b" || argument === "--background") options.background = true;
    else if (argument === "--json") options.json = true;
    else if (argument.startsWith("-")) throw errors.usage(`Unknown option: ${argument}`);
    else options.paths.push(argument);
  }
  if (options.paths.length > MAX_PATHS) throw errors.usage(`\`puppyone open\` accepts up to ${MAX_PATHS} paths.`);
  if (options.paths.some((value) => !value || value.includes("\0"))) throw errors.usage("Paths cannot be empty.");
  return options;
}

async function inspectTargets(paths, workingDirectory) {
  const targets = [];
  for (const typed of paths) {
    const absolute = path.resolve(workingDirectory, typed);
    const shown = displayName(typed, absolute);
    let stats;
    try {
      stats = await stat(absolute);
    } catch (error) {
      if (error?.code === "ENOENT" || error?.code === "ENOTDIR") throw errors.pathNotFound(shown, absolute);
      throw new CliError("OPEN_FAILED", `${shown} cannot be read: ${error.code ?? error.message}`, { path: absolute });
    }
    if (!stats.isFile() && !stats.isDirectory()) throw errors.notAFileOrFolder(shown, absolute);
    targets.push({ shown, absolute, kind: stats.isDirectory() ? "folder" : "file", size: stats.size });
  }
  return targets;
}

/** What the user typed, except `.`, `..` and `dir/`, which read better as the folder's name. */
function displayName(typed, absolute) {
  if (typed !== "." && typed !== ".." && !typed.endsWith(path.sep)) return typed;
  return path.basename(absolute) || absolute;
}

/** The app's own declaration, applied before it is asked or started. */
function precheck(item, capabilities) {
  if (item.kind === "folder") return;
  const name = path.basename(item.absolute).toLowerCase();
  const declared = capabilities.extensions.some((extension) => name.length > extension.length && name.endsWith(extension));
  if (!declared) throw errors.unsupportedType(item.shown, item.absolute);
  if (Number.isSafeInteger(capabilities.maxBytes) && item.size > capabilities.maxBytes) {
    throw errors.fileTooLarge(item.shown, item.absolute, capabilities.maxBytes);
  }
}

function report(response, { targets, target, options, output }) {
  if (response.ok !== true) {
    if (response.error?.code === "PROTOCOL_UNSUPPORTED") throw protocolError(response, target.app);
    throw errors.appError(response.error?.message);
  }
  if (!Array.isArray(response.results) || response.results.length !== targets.length) {
    throw errors.appError("the results do not match the request");
  }

  const app = response.app ?? target.app;
  const results = response.results.map((result, index) => ({
    path: targets[index].absolute,
    status: result.status,
    kind: result.kind ?? targets[index].kind,
    window: result.window ?? null,
    ...(result.status === "rejected" ? { error: result.error ?? { code: "OPEN_FAILED", message: "" } } : {}),
  }));
  const rejections = results.flatMap((result, index) => (result.status === "rejected"
    ? [rejectionError(result.error.code, targets[index].shown, result.path, target.capabilities.maxBytes, result.error.message)]
    : []));
  const appPayload = { app: { name: app?.name ?? null, version: app?.version ?? null, channel: app?.channel ?? null } };

  if (rejections.length === 0) {
    output.success(results.map((result, index) => describe(result, targets[index].shown, options.background)), {
      ...appPayload,
      results,
    });
    return 0;
  }
  if (output.json) {
    output.failure(rejections[0], { ...appPayload, results });
  } else {
    for (const [index, result] of results.entries()) {
      if (result.status !== "rejected") output.success([describe(result, targets[index].shown, options.background)]);
    }
    for (const rejection of rejections) output.failure(rejection);
  }
  return rejections[0].exitCode;
}

function describe(result, shown, background) {
  if (result.status === "focused") return `${shown} is already open in PuppyOne`;
  return `Opened ${shown} in PuppyOne${background ? " in the background" : ""}`;
}
