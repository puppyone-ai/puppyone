import { spawnSync } from "node:child_process";
import { lstatSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { defaultApplicationDirectories } from "./discovery.js";

// Never search the current project or run a second "puppyone" by name.
// Only the bundled Rust executable understands the personal and Chat grants.
const packaged = fileURLToPath(new URL(
  `../../runtime/${process.platform}-${process.arch}/puppyone-native${process.platform === "win32" ? ".exe" : ""}`,
  import.meta.url,
));

export function nativePaths(platform = process.platform, env = process.env) {
  // Use the package-local client only for ordinary npm invocations. A managed
  // session must keep the host-selected client and its per-turn credentials.
  if (platform === process.platform && env === process.env &&
      env.PUPPYONE_MANAGED_AGENT === undefined && env.PUPPYONE_COMPUTER_CONTEXT === undefined &&
      lstatSync(packaged, { throwIfNoEntry: false })?.isFile()) return [packaged];
  return installedPaths(platform, env);
}

export function installedPaths(platform = process.platform, env = process.env) {
  if (platform === "darwin") {
    return ["PuppyOne.app", "PuppyOne Internal.app"].flatMap((app) =>
      defaultApplicationDirectories().map((base) => path.posix.join(base, app, "Contents/MacOS/puppyone")));
  }
  if (platform === "win32") {
    const paths = [];
    if (path.win32.isAbsolute(env.LOCALAPPDATA ?? "")) {
      for (const app of ["PuppyOne", "PuppyOne Internal"]) {
        paths.push(path.win32.join(env.LOCALAPPDATA, "Programs", app, "puppyone.exe"));
      }
    }
    if (path.win32.isAbsolute(env.ProgramData ?? "")) {
      paths.push(path.win32.join(env.ProgramData, "PuppyOne", "bin", "puppyone.exe"));
    }
    return paths;
  }
  return platform === "linux" ? ["/opt/puppyone-agent/host/bin/puppyone", "/usr/bin/puppyone"] : [];
}

function resolveNative(candidates) {
  // Never follow a symlink back into npm's own bin directory.
  return candidates.find((file) => {
    try {
      // Older Windows GUI releases also used the case-insensitive name PuppyOne.exe.
      if (file !== packaged && file.toLowerCase().endsWith(".exe")) {
        const dir = path.dirname(file);
        const sibling = path.basename(dir).toLowerCase() === "bin" ? "PuppyOneTaskHelper.exe" : "puppy-one-rust.exe";
        if (!lstatSync(path.join(dir, sibling), { throwIfNoEntry: false })?.isFile()) return false;
      }
      return lstatSync(file, { throwIfNoEntry: false })?.isFile();
    }
    catch { return false; }
  });
}

// Use exactly the same binary as ls/inspect/execute, never another PATH search.
export function readNativeGuide({ candidates = nativePaths(), run = spawnSync } = {}) {
  const binary = resolveNative(candidates);
  if (!binary) return null;
  const result = run(binary, ["skill"], {
    shell: false, encoding: "utf8", windowsHide: true, timeout: 5000,
    stdio: ["ignore", "pipe", "pipe"], maxBuffer: 512 * 1024,
  });
  if (result.status === 2) return { legacy: true };
  if (result.error || result.status !== 0) throw new Error("Cannot read the bundled PuppyOne guide.");
  const lines = result.stdout.trimEnd().split(/\r?\n/);
  const version = lines.shift()?.match(/^\[puppyone:skill\] usage guide v([^\s]+)$/)?.[1];
  if (!version || lines.pop() !== `[puppyone:skill] end of guide v${version}` ||
      !lines.join("").trim() || lines.some((line) => line.startsWith("[puppyone:skill]"))) {
    throw new Error("Incomplete or incompatible bundled PuppyOne guide.");
  }
  return { version, body: lines.join("\n") };
}

export function runNative(args, {
  candidates = nativePaths(),
  run = spawnSync,
  stderr = process.stderr,
} = {}) {
  const binary = resolveNative(candidates);
  if (!binary) {
    stderr.write("Install or update PuppyOne to use personal computers. For Cloud credentials use puppyone cloud auth.\n");
    return 125;
  }
  // Never send old execute syntax to a pre-Apps Desktop.
  if (args[0]?.startsWith("@") && args[1] === "execute") {
    const script = args.length === 3 ? args[2] :
      args.length === 5 && args[2] === "--scope" && args[3] === "computer" &&
      process.env.PUPPYONE_MANAGED_AGENT === undefined && process.env.PUPPYONE_COMPUTER_CONTEXT === undefined ? args[4] : null;
    if (!script || !script.trim() || ["--scope", "--folder"].includes(script)) {
      stderr.write("Cannot convert this request to an Execute App grant.\n");
      return 125;
    }
    args = ["-c", args[0].slice(1), "run", "execute", "--", script];
  }
  const result = run(binary, args, { stdio: "inherit", shell: false });
  if (result.error || result.signal || result.status === null) {
    stderr.write("PuppyOne CLI interrupted. Command outcome unknown. Do not retry automatically.\n");
    return 125;
  }
  return result.status;
}
