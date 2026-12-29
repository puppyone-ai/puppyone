import { spawn } from "node:child_process";

import { CLI_LAUNCH_ARGUMENT } from "./contract.js";
import { EndpointUnavailable, sendRequest } from "./control-client.js";
import { errors } from "./errors.js";

const OPEN = "/usr/bin/open";
const RETRY_INTERVAL_MS = 100;

export function runCommand(command, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { shell: false, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => { stdout += chunk; });
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    child.once("error", reject);
    child.once("close", (code) => resolve({ code: code ?? 1, stderr, stdout }));
  });
}

/**
 * Starts PuppyOne through LaunchServices, as the Dock does. With
 * `forRequest`, PuppyOne waits for the CLI's request instead of restoring the
 * last project.
 */
export async function launchApp(appPath, { background = false, forRequest = false, runCommand: run }) {
  const args = [
    ...(background ? ["-g"] : []),
    "-a",
    appPath,
    ...(forRequest ? ["--args", CLI_LAUNCH_ARGUMENT] : []),
  ];
  const result = await run(OPEN, args);
  if (result.code !== 0) throw errors.launchFailed(result.stderr?.trim());
}

/**
 * Sends a request to a running PuppyOne, or starts it and sends the request
 * once it listens.
 */
export async function deliver({
  endpoint,
  payload,
  app,
  background,
  runCommand: run,
  launchTimeoutMs,
  requestTimeoutMs,
  send = sendRequest,
  sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
  now = Date.now,
}) {
  try {
    return await send(endpoint, payload, { timeoutMs: requestTimeoutMs });
  } catch (error) {
    if (!(error instanceof EndpointUnavailable)) throw error;
  }
  await launchApp(app.path, { background, forRequest: true, runCommand: run });
  const deadline = now() + launchTimeoutMs;
  for (;;) {
    try {
      return await send(endpoint, payload, { timeoutMs: requestTimeoutMs });
    } catch (error) {
      if (!(error instanceof EndpointUnavailable)) throw error;
    }
    if (now() >= deadline) throw errors.appTimeout();
    await sleep(RETRY_INTERVAL_MS);
  }
}
