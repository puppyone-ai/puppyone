import { homedir } from "node:os";

import { CLI_PROTOCOL, HELLO_TIMEOUT_MS, macUserDataPath, resolveEndpoint } from "./contract.js";
import { EndpointUnavailable, sendRequest } from "./control-client.js";
import { defaultApplicationDirectories, findApp } from "./discovery.js";
import { CliError, errors, formatSize } from "./errors.js";
import { runCommand as defaultRunCommand } from "./launch.js";
import { createOutput } from "./output.js";
import { channelOf, declaresCurrentProtocol, protocolError } from "./target.js";
import { version as cliVersion } from "../version.js";

export function checkHelp() {
  return `Usage: puppyone check [options]

Report whether \`puppyone open\` can work here, and what to do if not.
Never starts PuppyOne and never uses the network.

Options:
  --json                print one JSON document
  -h, --help            display help for command

Exits 0 when ready and 3 when something has to be installed or updated.
`;
}

export async function runCheck(argv, {
  environment = process.env,
  platform = process.platform,
  architecture = process.arch,
  homeDirectory = homedir(),
  uid = typeof process.getuid === "function" ? process.getuid() : null,
  applicationDirectories = defaultApplicationDirectories(homeDirectory),
  runCommand = defaultRunCommand,
  send = sendRequest,
  stdout = process.stdout,
  stderr = process.stderr,
} = {}) {
  const output = createOutput({ json: argv.includes("--json"), stdout, stderr });
  for (const argument of argv) {
    if (argument === "-h" || argument === "--help") {
      stdout.write(checkHelp());
      return 0;
    }
    if (argument !== "--json") {
      const error = new CliError("USAGE", `Unknown option: ${argument}`, { hint: "Run `puppyone check --help`." });
      output.failure(error);
      return error.exitCode;
    }
  }

  const problems = [];
  const app = await inspectApp({
    environment, platform, homeDirectory, uid, applicationDirectories, runCommand, send, problems,
  });
  const ready = problems.length === 0;
  const payload = {
    success: true,
    ready,
    cli: { version: cliVersion, protocol: CLI_PROTOCOL },
    platform: { os: platform, arch: architecture },
    app,
    problems: problems.map((problem) => ({
      code: problem.code,
      message: problem.message,
      ...(problem.hint ? { hint: problem.hint } : {}),
      ...(problem.url ? { url: problem.url } : {}),
    })),
  };
  output.report(describe(payload, problems), payload);
  return ready ? 0 : 3;
}

async function inspectApp({ environment, platform, homeDirectory, uid, applicationDirectories, runCommand, send, problems }) {
  const hosted = environment.PUPPYONE_CLI_ENDPOINT
    ? await hello(environment.PUPPYONE_CLI_ENDPOINT, send, problems)
    : null;
  if (hosted?.response) {
    return appReport({ installed: true, path: environment.PUPPYONE_APP_PATH || null, running: true, hello: hosted.response });
  }

  if (platform !== "darwin") {
    problems.push(errors.platformUnsupported(platform));
    return null;
  }
  const declaration = await findApp({ environment, applicationDirectories, runCommand });
  if (!declaration) {
    problems.push(errors.appNotInstalled());
    return { installed: false };
  }
  const base = {
    installed: true,
    path: declaration.path,
    name: declaration.name,
    version: declaration.version,
    channel: channelOf(declaration.bundleId),
  };
  if (!declaresCurrentProtocol(declaration)) {
    problems.push(errors.appUpdateRequired(declaration));
    return { ...base, running: null, protocol: declaration.protocol, open: null };
  }
  const endpoint = resolveEndpoint({ userDataPath: macUserDataPath(declaration.userDataName, homeDirectory), uid });
  const running = await hello(endpoint, send, problems, declaration);
  if (running?.response) return appReport({ ...base, running: true, hello: running.response });
  return {
    ...base,
    running: false,
    protocol: declaration.protocol,
    open: { extensions: declaration.openExtensions, maxBytes: declaration.openMaxBytes },
  };
}

/** Hello to a running PuppyOne. Null when nothing listens; a version mismatch is a problem. */
async function hello(endpoint, send, problems, app = null) {
  let response;
  try {
    response = await send(endpoint, { protocol: CLI_PROTOCOL, type: "hello" }, { timeoutMs: HELLO_TIMEOUT_MS });
  } catch (error) {
    if (error instanceof EndpointUnavailable) return null;
    if (error instanceof CliError) {
      problems.push(error);
      return {};
    }
    throw error;
  }
  if (response.ok === true) return { response };
  problems.push(response.error?.code === "PROTOCOL_UNSUPPORTED"
    ? protocolError(response, app)
    : errors.appError(response.error?.message));
  return {};
}

function appReport({ hello: response, ...base }) {
  return {
    ...base,
    name: response.app?.name ?? base.name ?? null,
    version: response.app?.version ?? base.version ?? null,
    channel: response.app?.channel ?? base.channel ?? null,
    protocol: response.protocol ?? null,
    open: response.open ?? null,
  };
}

function describe(payload, problems) {
  const { app } = payload;
  const lines = [`PuppyOne CLI  ${payload.cli.version}`];
  if (!app) lines.push(`PuppyOne      not available on ${payload.platform.os}`);
  else if (!app.installed) lines.push("PuppyOne      not installed");
  else {
    const running = { true: "running", false: "not running" }[String(app.running)] ?? null;
    const facts = [
      `${app.version ?? "unknown version"}${app.channel ? ` (${app.channel})` : ""}`,
      app.path,
      running,
    ].filter(Boolean);
    lines.push(`PuppyOne      ${facts.join(", ")}`);
    if (app.open) lines.push(`Open          Markdown, CSV, HTML files and folders, up to ${formatSize(app.open.maxBytes)}`);
  }
  if (problems.length === 0) lines.push("Ready");
  for (const problem of problems) {
    lines.push(`Not ready: ${problem.message}`);
    if (problem.hint) lines.push(`Hint: ${problem.hint}`);
  }
  return lines;
}
