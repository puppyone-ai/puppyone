// Run the release executables as separate processes. Use a disposable Server,
// real Unix sockets or Windows loopback, no account, and no Desktop approval dialogs.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { closeSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const cli = resolve(process.argv[2]);
const server = resolve(process.argv[3]);
const windows = process.platform === "win32";
const elevated = windows
  ? execFileSync("powershell.exe", ["-NoProfile", "-Command",
      "([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)"],
    { encoding: "utf8" }).trim() === "True"
  : process.getuid() === 0;
// Short absolute paths also exercise macOS's limited Unix socket path space.
const standardUser = process.argv.includes("--standard-user");
if (standardUser) assert.equal(elevated, false, "A standard user must exercise the positive path");
const base = windows ? (standardUser ? process.cwd() : tmpdir()) : "/tmp";
const home = mkdtempSync(join(base, "po-ipc-"));
const state = join(home, "state");
const data = join(state, "host-service");
const root = join(home, "Shared Files");
const note = join(root, "note.txt");
const env = {
  PATH: process.env.PATH, SystemRoot: process.env.SystemRoot,
  HOME: home, USERPROFILE: home, APPDATA: home, LOCALAPPDATA: home,
  TEMP: home, TMP: home, TMPDIR: home,
  PUPPYONE_ISOLATED_HOST: "1", PUPPYONE_RUST_DATA_DIR: state, PUPPYONE_HOST_DATA_DIR: state,
};
const opts = { env, cwd: home, encoding: "utf8", timeout: 15000 };
function request(args, error, input = "") {
  // Redirect from a file like a shell. A refused command may exit before a
  // parent finishes writing to a pipe. Preserve its exit code and diagnostic.
  const path = join(home, "stdin");
  writeFileSync(path, input);
  const fd = openSync(path, "r");
  let result;
  try {
    result = spawnSync(cli, ["-c", "local", "--json", ...args], { ...opts, stdio: [fd, "pipe", "pipe"] });
  } finally {
    closeSync(fd);
  }
  if (result.error) throw result.error;
  assert.equal(result.status, error ? 125 : 0, JSON.stringify({ args, ...result }));
  if (error) {
    assert.equal(JSON.parse(result.stderr).error.code, error, args.join(" "));
    assert.equal(result.stdout, "");
    return;
  }
  return JSON.parse(result.stdout);
}
function output(args) {
  const result = request(args);
  assert.equal(result.exit_code, 0);
  return Buffer.from(result.stdout_base64, "base64").toString("utf8");
}
const grant = (id, action, extra) => ({ caller: "local", id, action, ...extra });
const read = grant("files", "run", { root, operation: "read" });
const writePolicy = (...grants) => writeFileSync(join(data, "apps", "local.json"), JSON.stringify({ grants }));
const list = ["apps", "ls"];
const tool = ["run", "fixture", "--", "version", "--json"];
const cat = ["run", "files", "--", "cat", "/note.txt"];

function accept() {
  // Refusing to publish the control token must never look like a clean exit.
  const bad = join(home, "blocked");
  mkdirSync(join(bad, "host-service", "control-token"), { recursive: true });
  const failed = spawnSync(server, ["--headless", "--data-dir", bad], {
    ...opts, env: { ...env, PUPPYONE_RUST_DATA_DIR: bad, PUPPYONE_HOST_DATA_DIR: bad },
  });
  if (failed.error) throw failed.error;
  assert.equal(failed.status, 1, "Server reported success without its control token");
  if (elevated) {
    request(list, "apps_unavailable");
    console.log("Privileged Server refused the local Apps connection");
    return;
  }
  const rows = request(list);
  for (const id of ["execute", "files"]) {
    assert.equal(rows.find(row => row.id === id)?.callable, false);
  }
  assert.equal(request(["apps", "disable", "execute"]).enabled, false);
  assert.equal(request(["apps", "enable", "execute"]).enabled, true);
  mkdirSync(root);
  writeFileSync(note, "original");
  request(cat, "permission_denied");

  // Reuse a known native binary. Its own --json must survive argv forwarding.
  execFileSync(server, ["--apps", "register", "fixture", "1.0.0", cli], opts);
  const install = ["apps", "install", "fixture"];
  request(install, "permission_denied");
  writePolicy(read, grant("fixture", "install"));
  assert.equal(output(cat), "original");
  request(["run", "files", "--", "cat", "/../note.txt"], "permission_denied");
  // Also race an early refusal against several complete stdin frames.
  for (const input of ["forbidden", "x".repeat(192 * 1024)]) {
    request(["run", "-i", "files", "--", "write", "/note.txt"], "permission_denied", input);
  }
  assert.equal(readFileSync(note, "utf8"), "original");
  request(install);
  request(tool, "permission_denied");
  writePolicy(read, grant("fixture", "run"), grant("fixture", "disable"));
  assert.equal(JSON.parse(output(tool)).apps_protocol, 2);
  request(["apps", "disable", "fixture"]);
  request(tool, "app_disabled");
  writePolicy(grant("files", "list"));
  request(cat, "permission_denied");
  assert.deepEqual(request(list).map(row => row.id), ["files"]);
  console.log("Apps IPC passed: discovery, policy reload, scoped Files, install, argv, disable, revoke");
}

const child = spawn(server, ["--headless", "--data-dir", state], { cwd: home, env, stdio: "inherit" });
const closed = once(child, "close");
try {
  for (let i = 0; i < 200 && !existsSync(join(data, "control-token")); ++i) {
    assert.equal(child.exitCode, null, "Server exited before opening the control socket");
    await wait(100);
  }
  assert.ok(existsSync(join(data, "control-token")), "Server did not become ready");
  accept();
} finally {
  if (child.exitCode === null) child.kill();
  const kill = setTimeout(() => child.kill("SIGKILL"), 5000);
  await closed;
  clearTimeout(kill);
  rmSync(home, { recursive: true, force: true, maxRetries: 5 });
}
