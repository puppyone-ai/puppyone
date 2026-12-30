import { runNative } from "./app/native.js";
import { runApp } from "./app/cli.js";
import { runCheck } from "./app/check.js";
import { CliError } from "./app/errors.js";
import { runOpen } from "./app/open.js";
import { runSkill } from "./app/skill.js";
import { createOutput } from "./app/output.js";
import { runCloudCli } from "./cloud/program.js";
import { version } from "./version.js";

/** Commands earlier releases had, and where their work went. */
const REMOVED_COMMANDS = Object.freeze({
  desktop: "Run `puppyone` to open PuppyOne, or `puppyone open <path>` to open a file or folder.",
  access: "Create Access Point keys in PuppyOne Cloud, then run `puppyone cloud ap login`.",
  import: "Import data from PuppyOne Cloud.",
  synchronize: "Manage synchronization in PuppyOne Cloud.",
  gateway: "Connect accounts and data sources in PuppyOne Cloud.",
  chat: "Chat in PuppyOne or PuppyOne Cloud.",
});

export function rootHelp() {
  return `Usage: puppyone [options] [command]

Open PuppyOne, or work with PuppyOne Cloud. With no command, open PuppyOne.

Commands:
  version --json         show the CLI version and distribution
  account <command>      personal computer login, logout or whoami
  login|logout|whoami    legacy npm aliases for Cloud auth
  ls [--json]            list personal computers
  -c NAME inspect        inspect a computer or local
  -c NAME apps ls        discover permitted Headless Apps
  -c NAME apps ACTION ID inspect, manage, describe or read an App skill
  -c NAME apps status|cancel RUN_ID    inspect or stop your background run
  -c NAME run ID -- ...  forward literal arguments to one authorized App
  open [path...]        open files and folders in PuppyOne
  check                 check that \`puppyone open\` can work here
  skill [install]       print the Agent usage guide, or install the Agent Skill
  cloud [args...]       run the namespaced PuppyOne Cloud CLI
  auth                  Cloud authentication (legacy-compatible shortcut)
  org                   Cloud organization management
  project|p             Cloud project management
  template|tmpl         Cloud project templates
  config                Cloud CLI configuration
  ap                    Cloud active Access Point management
  fs                    Cloud filesystem operations
  status                Cloud project dashboard
  help [command]        display help for command

Options:
  --intro               replay the PuppyOne intro animation
  --no-intro            skip the intro animation for this launch
  -V, --version         output the version number
  -h, --help            display help for command

The CLI never downloads or installs PuppyOne. Get it from
https://www.puppyone.ai/download

Existing Cloud commands remain valid, for example:
  puppyone auth whoami
  puppyone fs ls /
`;
}

export async function runCli(
  argv,
  {
    appRunner = runApp,
    nativeRunner = runNative,
    cloudRunner = runCloudCli,
    checkRunner = runCheck,
    openRunner = runOpen,
    skillRunner = runSkill,
    stdout = process.stdout,
    stderr = process.stderr,
  } = {},
) {
  const args = [...argv];
  const [command, ...rest] = args;

  const managed = process.env.PUPPYONE_MANAGED_AGENT !== undefined || process.env.PUPPYONE_COMPUTER_CONTEXT !== undefined;
  if (managed) {
    if (["-c", "--computer", "--timeout", "--json", "ls", "run", "apps", "inspect", "version", "skill", "--help", "-h", "--version", "-V", "-v"].includes(command) || command?.startsWith("@")) {
      return nativeRunner(args, { stderr });
    }
    stderr.write("Only the selected computers and Headless Apps are available in Chat.\n");
    return 125;
  }
  if ((command === "version" && rest.length === 0) || command === "-v") {
    stdout.write(version + "\n");
    return 0;
  }
  if (command === "version" && rest.length === 1 && rest[0] === "--json") {
    stdout.write(JSON.stringify({
      cli: version, build: null, distribution: "npm", apps_protocol: 2,
      platform: process.platform === "darwin" ? "macos" : process.platform === "win32" ? "windows" : process.platform,
      arch: process.arch === "arm64" ? "aarch64" : process.arch === "x64" ? "x86_64" : process.arch,
    }) + "\n");
    return 0;
  }
  if (command === "account") {
    if (!["login", "logout", "whoami"].includes(rest[0])) {
      stderr.write("Usage: puppyone account login | logout | whoami [--json]\n");
      return 2;
    }
    // Passing only the subcommand keeps Desktop 0.7.1 usable.
    return nativeRunner(rest, { stderr });
  }
  if (["login", "logout", "whoami"].includes(command)) {
    // npm 0.3.x directed these aliases to Cloud. Never reinterpret a Cloud
    // logout as revocation of the user's private computer session.
    stderr.write(`Legacy npm alias for puppyone cloud auth ${command}. Use puppyone account ${command} for personal computers.\n`);
    return cloudRunner(["auth", ...args], { commandName: "puppyone" });
  }
  if (command?.startsWith("@") || ["ls", "-c", "--computer", "--timeout", "inspect", "apps", "run"].includes(command) || (command === "--json" && ["ls", "-c", "--computer", "--timeout"].includes(rest[0]))) {
    return nativeRunner(args, { stderr });
  }
  if (!command || command === "--intro" || command === "--no-intro") {
    return appRunner(args);
  }
  if (command === "open") return openRunner(rest);
  if (command === "check") return checkRunner(rest);
  if (command === "skill" && (rest[0] === "uninstall" || rest.includes("--all"))) return nativeRunner(args, { stderr });
  if (command === "skill") return skillRunner(rest);
  if (Object.hasOwn(REMOVED_COMMANDS, command)) return removed(command, args, { stdout, stderr });
  if (command === "cloud") {
    if (Object.hasOwn(REMOVED_COMMANDS, rest[0])) return removed(rest[0], rest, { stdout, stderr });
    return cloudRunner(rest, {
      commandName: "puppyone cloud",
      stdout,
    });
  }
  if (command === "-h" || command === "--help") {
    stdout.write(rootHelp());
    return 0;
  }
  if (command === "-V" || command === "--version") {
    stdout.write(`${version}\n`);
    return 0;
  }
  if (command === "help" && rest.length === 0) {
    stdout.write(rootHelp());
    return 0;
  }
  if (command === "help" && rest[0] === "open") return openRunner(["--help"]);
  if (command === "help" && rest[0] === "check") return checkRunner(["--help"]);
  if (command === "help" && rest[0] === "skill") return skillRunner(["--help"]);
  if (command === "help" && rest[0] === "cloud") {
    return cloudRunner(["--help"], {
      commandName: "puppyone cloud",
      stdout,
    });
  }

  // Keep every pre-0.3 Cloud invocation working without requiring "cloud".
  return cloudRunner(args, {
    commandName: "puppyone",
    stdout,
  });
}

function removed(command, args, { stdout, stderr }) {
  const error = new CliError("COMMAND_REMOVED", `\`puppyone ${command}\` was removed.`, { hint: REMOVED_COMMANDS[command] });
  createOutput({ json: args.includes("--json"), stdout, stderr }).failure(error);
  return error.exitCode;
}
