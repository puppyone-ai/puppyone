import { homedir } from "node:os";

import {
  CLI_PROTOCOL,
  HELLO_TIMEOUT_MS,
  macUserDataPath,
  resolveEndpoint,
} from "./contract.js";
import { EndpointUnavailable, sendRequest } from "./control-client.js";
import { findApp } from "./discovery.js";
import { errors } from "./errors.js";

/**
 * The PuppyOne a local command talks to: the one hosting this terminal when
 * PUPPYONE_CLI_ENDPOINT answers, otherwise the installed app found on disk.
 *
 * `app` is what is known about it, `capabilities` is what it declares it
 * opens, and `launchPath` is set when the CLI may start it.
 */
export async function resolveTarget({
  environment,
  platform,
  homeDirectory = homedir(),
  uid,
  applicationDirectories,
  runCommand,
  send = sendRequest,
}) {
  const hosted = await helloHostingApp({ environment, send });
  if (hosted) return hosted;

  if (platform !== "darwin") throw errors.platformUnsupported(platform);
  const app = await findApp({ environment, applicationDirectories, runCommand });
  if (!app) throw errors.appNotInstalled();
  if (!declaresCurrentProtocol(app)) throw errors.appUpdateRequired(app);
  return {
    endpoint: resolveEndpoint({ userDataPath: macUserDataPath(app.userDataName, homeDirectory), uid }),
    app: { name: app.name, version: app.version, channel: channelOf(app.bundleId), path: app.path },
    capabilities: { extensions: app.openExtensions, maxBytes: app.openMaxBytes },
    launchPath: app.path,
    declaration: app,
  };
}

export function declaresCurrentProtocol(app) {
  return Number.isInteger(app?.protocol)
    && app.protocol >= CLI_PROTOCOL
    && Boolean(app.userDataName)
    && Array.isArray(app.openExtensions);
}

/** Turns a protocol refusal into what the user has to update. */
export function protocolError(response, app) {
  if (Number.isInteger(response?.minProtocol) && CLI_PROTOCOL < response.minProtocol) return errors.cliUpdateRequired();
  return errors.appUpdateRequired(response?.app ?? app);
}

export function channelOf(bundleId) {
  if (bundleId === "ai.puppyone.desktop") return "stable";
  if (bundleId === "ai.puppyone.desktop.internal") return "internal";
  if (bundleId === "ai.puppyone.desktop.dev") return "dev";
  return null;
}

async function helloHostingApp({ environment, send }) {
  const endpoint = environment.PUPPYONE_CLI_ENDPOINT;
  if (!endpoint) return null;
  let hello;
  try {
    hello = await send(endpoint, { protocol: CLI_PROTOCOL, type: "hello" }, { timeoutMs: HELLO_TIMEOUT_MS });
  } catch (error) {
    // A terminal that outlived its PuppyOne falls back to the installed app.
    if (error instanceof EndpointUnavailable) return null;
    throw error;
  }
  if (hello.ok !== true) {
    if (hello.error?.code === "PROTOCOL_UNSUPPORTED") throw protocolError(hello, hello.app);
    throw errors.appError(hello.error?.message);
  }
  return {
    endpoint,
    app: { ...hello.app, path: environment.PUPPYONE_APP_PATH || null },
    capabilities: {
      extensions: Array.isArray(hello.open?.extensions) ? hello.open.extensions : [],
      maxBytes: hello.open?.maxBytes ?? null,
    },
    launchPath: null,
    hello,
  };
}
