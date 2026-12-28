// Exercise an unpacked npm release in an isolated profile, without credentials.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { version } from "../src/version.js";

const pkg = resolve(process.argv[2]);
const home = mkdtempSync(join(tmpdir(), "puppyone-cli-smoke-"));
const read = path => readFileSync(join(pkg, path), "utf8");
const env = {
  PATH: process.env.PATH, SystemRoot: process.env.SystemRoot,
  HOME: home, USERPROFILE: home, APPDATA: home, LOCALAPPDATA: home,
  PUPPYONE_RUST_DATA_DIR: join(home, "state"),
};
const command = (...args) => execFileSync(process.execPath, [join(pkg, "bin/puppyone.js"), ...args],
  { cwd: home, env, encoding: "utf8", timeout: 15000 });
try {
  const manifest = JSON.parse(read("package.json"));
  assert.equal(manifest.name, "puppyone");
  assert.equal(manifest.version, version);
  assert.equal(manifest.bin.puppyone, "bin/puppyone.js");
  assert.equal(manifest.scripts?.postinstall, undefined);
  const info = JSON.parse(command("version", "--json"));
  assert.equal(info.distribution, "npm");
  assert.equal(info.cli, version);
  assert.equal(command("--version").trim(), version);
  assert.match(command("cloud", "--help"), /auth/);
  const guide = command("skill").trimEnd().split(/\r?\n/);
  assert.equal(guide.filter(line => line.startsWith("[puppyone:skill]")).length, 2);
  assert.equal(guide.at(-1), "[puppyone:skill] end of guide v" + version);
  assert.ok(guide.some(line => line.includes("Native CLI v" + version)));
  command("skill", "install", "--dir", join(home, "skills"));
  assert.equal(readFileSync(join(home, "skills/puppyone/SKILL.md"), "utf8"), read("skills/puppyone/SKILL.md"));
  console.log("Installed CLI, Cloud help, native guide and Skill verified", version, process.platform, process.arch);
} finally {
  rmSync(home, { recursive: true, force: true });
}
