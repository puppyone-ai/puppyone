import { createHash } from "node:crypto";
import { cp, lstat, mkdir, mkdtemp, readdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { readNativeGuide } from "./native.js";
import { CliError } from "./errors.js";
import { createOutput } from "./output.js";
import { version as cliVersion } from "../version.js";

export const SKILL_NAME = "puppyone";
const GUIDE_PATH = fileURLToPath(new URL("./skill-guide.md", import.meta.url));
const SKILL_SOURCE = fileURLToPath(new URL(`../../skills/${SKILL_NAME}/`, import.meta.url));
// Present only in copies this CLI installed, so it never replaces anyone else's.
const MARKER = ".puppyone-cli.json";

export function skillHelp() {
  return `Usage: puppyone skill [install [options]]

Print the usage guide the puppyone Agent Skill follows, matching this CLI.

  puppyone skill install    install the puppyone Skill for Agents

Install options:
  --dir <path>          install into this skills directory instead
  --force               replace a copy this CLI did not install
  --json                print one JSON document
  -h, --help            display help for command

By default the Skill goes to ~/.agents/skills, and to ~/.claude/skills when
~/.claude exists. A copy installed by someone else is left alone unless
--force is given.
`;
}

/** The guide with the version lines an Agent uses to notice truncated output. */
export async function renderGuide(versionNumber = cliVersion, native = readNativeGuide()) {
  const preview = (await readFile(GUIDE_PATH, "utf8")).trimEnd();
  const remote = native?.body
    ? `Native CLI v${native.version}\n\n${native.body}`
    : native?.legacy
      ? "The bundled CLI predates native guides. Check its --help before using personal computer commands."
      : "No bundled CLI was found. Cross-device execution is unavailable.";
  return [
    `[puppyone:skill] ${SKILL_NAME} usage guide v${versionNumber}`,
    remote,
    ...(!native?.body ? [
      "Phones are host resources. This CLI has no verified phone directory. " +
      "Stop here for phone requests. Computer Use requires the Cua Driver CLI (`cua-driver`) " +
      "on the owning computer, never MCP. iPhone Mirroring requires that Mac. " +
      "Android requires verified ADB access or an authorized mirror. Never substitute the current desktop.",
    ] : []),
    `# npm CLI v${versionNumber} · File preview`,
    preview,
    `[puppyone:skill] end of guide v${versionNumber}`,
  ].join("\n\n") + "\n";
}

export async function runSkill(argv, {
  homeDirectory = homedir(),
  source = SKILL_SOURCE,
  nativeGuide = readNativeGuide,
  stdout = process.stdout,
  stderr = process.stderr,
} = {}) {
  const output = createOutput({ json: argv.includes("--json"), stdout, stderr });
  try {
    if (argv.includes("-h") || argv.includes("--help")) {
      stdout.write(skillHelp());
      return 0;
    }
    if (argv.length === 0) {
      stdout.write(await renderGuide(cliVersion, nativeGuide()));
      return 0;
    }
    if (argv[0] !== "install") throw usage(`Unknown argument: ${argv[0]}`);

    if (process.env.PUPPYONE_MANAGED_AGENT !== undefined || process.env.PUPPYONE_COMPUTER_CONTEXT !== undefined) {
      throw new CliError("APP_ERROR", "Cannot change Agent settings in a managed session.");
    }
    const options = parseInstallArguments(argv.slice(1));
    const directories = options.directories.length > 0
      ? options.directories.map((directory) => path.resolve(directory))
      : await defaultSkillDirectories(homeDirectory);
    const targets = [];
    for (const directory of directories) {
      const target = path.join(directory, SKILL_NAME);
      const status = await install(source, target, options.force);
      targets.push({ path: target, status });
      if (status !== "skipped" && (process.platform === "darwin" || process.env.PUPPYONE_CLI_ENDPOINT)) {
        await retireLegacy(directory);
      }
    }
    output.success(targets.map((target) => describe(target, homeDirectory)), { skill: SKILL_NAME, version: cliVersion, targets });
    return 0;
  } catch (error) {
    if (!(error instanceof CliError)) throw error;
    output.failure(error);
    return error.exitCode;
  }
}

function parseInstallArguments(argv) {
  const options = { directories: [], force: false };
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === "--force") options.force = true;
    else if (argument === "--json") continue;
    else if (argument === "--dir") {
      const value = argv[index + 1];
      if (!value || value.startsWith("-")) throw usage("--dir needs a directory.");
      options.directories.push(value);
      index += 1;
    } else throw usage(`Unknown option: ${argument}`);
  }
  return options;
}

/** ~/.agents/skills is read by most Agents; Claude Code reads only its own directory. */
async function defaultSkillDirectories(homeDirectory) {
  const directories = [path.join(homeDirectory, ".agents", "skills")];
  if (await exists(path.join(homeDirectory, ".claude"))) directories.push(path.join(homeDirectory, ".claude", "skills"));
  return directories;
}

// Fingerprint only ordinary files. Extra files, links and edited content
// prevent migration, even if a marker from an older install is present.
async function fingerprint(root) {
  const hash = createHash("sha256");
  async function visit(dir) {
    for (const name of (await readdir(path.join(root, dir))).sort()) {
      const rel = dir ? `${dir}/${name}` : name;
      if (rel === MARKER) continue;
      const file = path.join(root, rel);
      const meta = await lstat(file);
      if (meta.isDirectory()) { if (!await visit(rel)) return false; }
      else if (meta.isFile() && meta.size <= 1024 * 1024) {
        hash.update(rel + "\0").update(await readFile(file)).update("\0");
      } else return false;
    }
    return true;
  }
  return await visit("") ? hash.digest("hex") : null;
}

async function ownership(dir) {
  try {
    if (!(await lstat(dir)).isDirectory()) return null;
    const file = path.join(dir, MARKER);
    if (!(await lstat(file)).isFile()) return null;
    const marker = JSON.parse(await readFile(file, "utf8"));
    if (marker.installedBy !== "puppyone-cli") return null;
    const digest = await fingerprint(dir);
    return digest ? { marker, digest } : null;
  } catch { return null; }
}

async function retireLegacy(directory) {
  const legacy = path.join(directory, "puppyone-open");
  const old = await ownership(legacy);
  // 0.5.0 did not store a digest. Only its exact shipped tree is eligible.
  if (old?.marker.version === "0.5.0" &&
      old.digest === "cb995847a4928aeb3275d3e0ab99371c54a0854496c701edbfbff73ad5f95ee3") {
    await rm(legacy, { recursive: true });
  }
}

async function isMatchingNative(source, target) {
  try {
    if (!(await lstat(path.join(target, ".puppyone-native"))).isFile() ||
        !(await lstat(path.join(target, "references"))).isDirectory()) return false;
    for (const name of ["SKILL.md", "references/setup.md"]) {
      const file = path.join(target, name);
      if (!(await lstat(file)).isFile() || !(await readFile(file)).equals(await readFile(path.join(source, name)))) return false;
    }
    return true;
  } catch { return false; }
}

async function install(source, target, force) {
  const current = await lstat(target).catch((error) => {
    if (error.code !== "ENOENT") throw error;
    return null;
  });
  const info = current && await ownership(target);
  const ours = Boolean(info && info.digest === info.marker.digest);
  if (current && !ours && !force) {
    // Desktop owns the same entry. Keep its receipt, and let the migration
    // retire the old unmodified preview-only copy when all files agree.
    if (current.isDirectory() && await isMatchingNative(source, target)) return "unchanged";
    return "skipped";
  }
  const digest = await fingerprint(source);
  if (!digest) throw new CliError("APP_ERROR", "Invalid Skill source.");
  if (ours && info.digest === digest) return "unchanged";

  const parent = path.dirname(target);
  await mkdir(parent, { recursive: true });
  const staging = await mkdtemp(path.join(parent, ".puppyone-install-"));
  const retired = path.join(staging, "previous");
  const fresh = path.join(staging, "next");
  try {
    await cp(source, fresh, { recursive: true });
    await writeFile(path.join(fresh, MARKER), JSON.stringify({
      installedBy: "puppyone-cli", version: cliVersion, digest,
    }) + "\n");
    if (current) await rename(target, retired);
    try { await rename(fresh, target); }
    catch (error) {
      if (current) await rename(retired, target);
      throw error;
    }
    if (current) await rm(retired, { recursive: true, force: true });
  } finally {
    // If rollback itself failed, leave the original copy in place for recovery.
    try {
      await lstat(retired);
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
      await rm(staging, { recursive: true, force: true });
    }
  }
  return !current ? "installed" : ours ? "updated" : "replaced";
}

function describe({ path: target, status }, homeDirectory) {
  const shown = target.startsWith(`${homeDirectory}${path.sep}`) ? `~${target.slice(homeDirectory.length)}` : target;
  if (status === "unchanged") return `Kept ${SKILL_NAME} in ${shown}`;
  if (status === "skipped") return `Left ${shown} alone: it is user-managed or modified. Use --force to replace it.`;
  return `${status[0].toUpperCase()}${status.slice(1)} ${SKILL_NAME} in ${shown}`;
}

function usage(message) {
  return new CliError("USAGE", message, { hint: "Run `puppyone skill --help`." });
}

async function exists(target) {
  return lstat(target).then(() => true, () => false);
}
