// Assemble the npm payload from the exact Rust build tested on each runner.
// No postinstall, runtime downloads, name-based lookup or npm credentials.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, lstatSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
import { version } from "../src/version.js";

const root = fileURLToPath(new URL("../runtime/", import.meta.url));
const targets = ["darwin-arm64", "darwin-x64", "linux-arm64", "linux-x64", "win32-x64"];
const target = process.platform + "-" + process.arch;
const executable = t => t.startsWith("win32-") ? "puppyone-native.exe" : "puppyone-native";
const digest = file => createHash("sha256").update(readFileSync(file)).digest("hex");
const endpoints = {
  schemaVersion: 1, apiBase: "https://api.puppyone.ai/api/v1", webOrigin: "https://try.puppyone.ai",
};
const [action, source] = process.argv.slice(2);
const expectedCommit = execFileSync("git", ["rev-parse", "HEAD"], { encoding: "utf8" }).trim();

if (action === "stage" && source) {
  assert.ok(targets.includes(target), "Unsupported runner " + target);
  const binary = resolve(source);
  const run = args => execFileSync(binary, args, { encoding: "utf8", timeout: 15000 }).trimEnd();
  const info = JSON.parse(run(["version", "--json"]));
  assert.equal(info.distribution, "native");
  assert.equal(info.apps_protocol, 2);
  assert.match(run(["--help"]), /-c COMPUTER run/);
  assert.equal(info.cli, version);
  assert.equal(info.platform, { linux: "linux", darwin: "macos", win32: "windows" }[process.platform]);
  assert.equal(info.arch, process.arch === "arm64" ? "aarch64" : "x86_64");
  assert.equal(run(["--version"]), "puppyone " + version);
  const guide = run(["skill"]).split(/\r?\n/);
  assert.equal(guide[0], "[puppyone:skill] usage guide v" + version);
  assert.equal(guide.at(-1), "[puppyone:skill] end of guide v" + version);
  if (process.env.GITHUB_ACTIONS) assert.equal(info.build, expectedCommit);
  const dir = join(root, target);
  mkdirSync(dir, { recursive: true });
  const dest = join(dir, executable(target));
  copyFileSync(binary, dest);
  chmodSync(dest, 0o755);
  writeFileSync(join(dir, "desktop-cloud.json"), JSON.stringify(endpoints) + "\n");
  writeFileSync(join(dir, "build.json"), JSON.stringify({
    target, version, build: info.build, sha256: digest(dest),
  }) + "\n");
  console.log("Staged", target, version, info.build || "local only");
} else if (action === "verify") {
  assert.deepEqual(readdirSync(root).sort(), targets, "Expected all five native payloads");
  for (const t of targets) {
    const dir = join(root, t);
    assert.ok(lstatSync(dir).isDirectory());
    const names = ["build.json", "desktop-cloud.json", executable(t)];
    assert.deepEqual(readdirSync(dir).sort(), names);
    for (const name of names) assert.ok(lstatSync(join(dir, name)).isFile());
    const file = join(dir, executable(t));
    const metadata = JSON.parse(readFileSync(join(dir, "build.json"), "utf8"));
    assert.deepEqual(metadata, { target: t, version, build: expectedCommit, sha256: digest(file) });
    assert.deepEqual(JSON.parse(readFileSync(join(dir, "desktop-cloud.json"), "utf8")), endpoints);
    // GitHub artifact downloads lose the executable bit.
    chmodSync(file, 0o755);
  }
  console.log("Verified", targets.length, "platforms at", expectedCommit, version);
} else {
  throw new Error("Expected stage <native executable> or verify");
}
