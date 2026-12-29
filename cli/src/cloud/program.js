import { Command } from "commander";
import { version } from "../version.js";

import { registerAuth, registerLegacyAuthAliases } from "../commands/auth.js";
import { registerOrg } from "../commands/org.js";
import { registerProject } from "../commands/project.js";
import { registerTemplate } from "../commands/template.js";
import { registerConfig } from "../commands/config-cmd.js";
import { registerAp } from "../commands/ap/index.js";
import { registerFs } from "../commands/fs/index.js";
import { registerHosts } from "../commands/hosts.js";
import { registerGlobalCommands } from "../commands/global.js";

export function createCloudProgram({ commandName = "puppyone" } = {}) {
  const program = new Command();

  program
    .name(commandName)
    .description("PuppyOne Cloud CLI — cloud file system for AI agents")
    .version(version, "-V, --version")
    .enablePositionalOptions();

  program
    .option("-u, --api-url <url>", "PuppyOne API URL (overrides config)")
    .option("-k, --api-key <key>", "API key / token (overrides config)")
    .option("--json", "output as JSON (for AI / scripts)")
    .option("-v, --verbose", "verbose output")
    .option("-p, --project <id>", "project ID (overrides active project)")
    .option("-o, --org <id>", "organization ID (overrides active org)");

  registerAuth(program);
  registerOrg(program);
  registerProject(program);
  registerTemplate(program);
  registerConfig(program);
  registerAp(program);
  registerFs(program);
  registerHosts(program);
  registerLegacyAuthAliases(program);
  registerGlobalCommands(program);

  return program;
}

export async function runCloudCli(
  argv,
  { commandName = "puppyone", stdout = process.stdout } = {},
) {
  const program = createCloudProgram({ commandName });
  if (argv.length === 0) {
    stdout.write(`${program.helpInformation()}\n`);
    return 0;
  }
  await program.parseAsync(argv, { from: "user" });
  return 0;
}
