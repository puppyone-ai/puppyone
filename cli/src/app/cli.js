import { homedir } from "node:os";

import { defaultApplicationDirectories, findApp } from "./discovery.js";
import { CliError, errors } from "./errors.js";
import { showIntro } from "./intro.js";
import { launchApp, runCommand as defaultRunCommand } from "./launch.js";
import { createOutput } from "./output.js";

/**
 * Bare `puppyone`: open PuppyOne the way the Dock does. It never downloads
 * or installs anything; PuppyOne comes from the website's notarized
 * installer and updates itself.
 */
export async function runApp(argv, {
  environment = process.env,
  platform = process.platform,
  homeDirectory = homedir(),
  applicationDirectories = defaultApplicationDirectories(homeDirectory),
  runCommand = defaultRunCommand,
  introRunner = showIntro,
  stdout = process.stdout,
  stderr = process.stderr,
} = {}) {
  const output = createOutput({ stdout, stderr });
  try {
    const introMode = parseAppArguments(argv);
    if (platform !== "darwin") throw errors.platformUnsupported(platform);
    const app = await findApp({ environment, applicationDirectories, runCommand });
    if (!app) throw errors.appNotInstalled();
    await introRunner({ environment, mode: introMode, stdout });
    await launchApp(app.path, { runCommand });
    return 0;
  } catch (error) {
    if (!(error instanceof CliError)) throw error;
    output.failure(error);
    return error.exitCode;
  }
}

function parseAppArguments(argv) {
  let introMode = "auto";
  for (const argument of argv) {
    if (argument === "--intro") introMode = "always";
    else if (argument === "--no-intro") introMode = "never";
    else throw errors.usage(`Unknown option: ${argument}`);
  }
  return introMode;
}
