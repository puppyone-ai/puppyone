import assert from "node:assert/strict";
import fs from "node:fs";

import { runNative, installedPaths } from "../src/app/native.js";
import { fileURLToPath } from "node:url";
import { rootHelp, runCli } from "../src/router.js";
import { version } from "../src/version.js";

function createHarness() {
  const calls = [];
  let output = "";
  return {
    calls,
    get output() {
      return output;
    },
    dependencies: {
      cloudRunner: async (args, options) => {
        calls.push({ kind: "cloud", args, options });
        return 0;
      },
      appRunner: async (args) => {
        calls.push({ kind: "app", args });
        return 0;
      },
      openRunner: async (args) => {
        calls.push({ kind: "open", args });
        return 0;
      },
      checkRunner: async (args) => {
        calls.push({ kind: "check", args });
        return 0;
      },
      skillRunner: async (args) => {
        calls.push({ kind: "skill", args });
        return 0;
      },
      stdout: {
        write(value) {
          output += value;
        },
      },
      stderr: {
        write(value) {
          output += value;
        },
      },
    },
  };
}

{
  const harness = createHarness();
  assert.equal(await runCli([], harness.dependencies), 0);
  assert.deepEqual(harness.calls, [{ kind: "app", args: [] }]);
}

{
  const harness = createHarness();
  await runCli(["--no-intro"], harness.dependencies);
  assert.deepEqual(harness.calls, [{ kind: "app", args: ["--no-intro"] }]);
}

{
  const harness = createHarness();
  await runCli(["open", "report.md"], harness.dependencies);
  assert.deepEqual(harness.calls, [{ kind: "open", args: ["report.md"] }]);
}

{
  const harness = createHarness();
  await runCli(["help", "open"], harness.dependencies);
  assert.deepEqual(harness.calls, [{ kind: "open", args: ["--help"] }]);
}

{
  const harness = createHarness();
  await runCli(["check", "--json"], harness.dependencies);
  await runCli(["help", "check"], harness.dependencies);
  assert.deepEqual(harness.calls, [{ kind: "check", args: ["--json"] }, { kind: "check", args: ["--help"] }]);
}

{
  const harness = createHarness();
  await runCli(["skill"], harness.dependencies);
  await runCli(["skill", "install", "--force"], harness.dependencies);
  await runCli(["help", "skill"], harness.dependencies);
  assert.deepEqual(harness.calls, [
    { kind: "skill", args: [] },
    { kind: "skill", args: ["install", "--force"] },
    { kind: "skill", args: ["--help"] },
  ]);
}

// Removed commands say where their work went instead of reaching the Cloud parser.
for (const argv of [["desktop"], ["access", "ls"], ["cloud", "access", "ls"], ["gateway"], ["chat"], ["import"], ["synchronize"]]) {
  const harness = createHarness();
  assert.equal(await runCli(argv, harness.dependencies), 2, argv.join(" "));
  assert.deepEqual(harness.calls, []);
  assert.match(harness.output, /^Error: `puppyone \w+` was removed\.\nHint: /);
}
{
  const harness = createHarness();
  await runCli(["access", "--json"], harness.dependencies);
  assert.equal(JSON.parse(harness.output).error.code, "COMMAND_REMOVED");
}

{
  const harness = createHarness();
  await runCli(["cloud", "auth", "whoami"], harness.dependencies);
  assert.equal(harness.calls[0].kind, "cloud");
  assert.deepEqual(harness.calls[0].args, ["auth", "whoami"]);
  assert.equal(harness.calls[0].options.commandName, "puppyone cloud");
}

{
  const harness = createHarness();
  await runCli(["fs", "ls", "/"], harness.dependencies);
  assert.equal(harness.calls[0].kind, "cloud");
  assert.deepEqual(harness.calls[0].args, ["fs", "ls", "/"]);
  assert.equal(harness.calls[0].options.commandName, "puppyone");
}

{
  const harness = createHarness();
  await runCli(["--help"], harness.dependencies);
  assert.match(harness.output, /open \[path\.\.\.\]/);
  assert.match(harness.output, /^  check  /m);
  assert.match(harness.output, /skill \[install\]/);
  assert.match(harness.output, /never downloads or installs PuppyOne/);
  assert.doesNotMatch(harness.output, /desktop/i);
  assert.match(harness.output, /cloud \[args/);
  assert.deepEqual(harness.calls, []);
  assert.match(rootHelp(), /legacy-compatible shortcut/);
}

{
  const harness = createHarness();
  await runCli(["--version"], harness.dependencies);
  assert.equal(harness.output, `${version}\n`);
}

const packageJson = JSON.parse(
  fs.readFileSync(new URL("../package.json", import.meta.url), "utf8"),
);
assert.equal(packageJson.version, version);

for (const operation of ["login", "logout", "whoami"]) {
  const h = createHarness();
  const args = operation === "login" ? [operation, "--api-url", "https://example.com"] : [operation];
  await runCli(args, { ...h.dependencies, nativeRunner() { assert.fail("Cloud alias reached native account"); } });
  assert.deepEqual(h.calls[0].args, ["auth", ...args]);
  assert.match(h.output, /cloud auth/);
  const account = createHarness();
  assert.equal(await runCli(["account", operation], {
    ...account.dependencies, nativeRunner(received) { assert.deepEqual(received, [operation]); return 13; },
  }), 13);
  assert.deepEqual(account.calls, []);
}
{
  const h = createHarness();
  assert.equal(await runCli(["account", "ls"], h.dependencies), 2);
  assert.deepEqual(h.calls, []);
  const info = createHarness();
  await runCli(["version", "--json"], info.dependencies);
  assert.equal(JSON.parse(info.output).cli, version);
  assert.equal(JSON.parse(info.output).distribution, "npm");
}

for (const args of [["@Studio Mac","execute","echo '$HOME' | cat"], ["ls","--json"], ["@CNM","inspect"]]) {
  const h = createHarness();
  const status = await runCli(args, { ...h.dependencies, nativeRunner(received) {
    assert.deepEqual(received, args);
    return 13;
  } });
  assert.equal(status, 13);
  assert.deepEqual(h.calls, []);
}
{
  const file = fileURLToPath(import.meta.url);
  const args = ["@CNM", "execute", "echo $env:TEMP"];
  const h = createHarness();
  const opts = { ...h.dependencies, candidates: [file], run(binary, argv, options) {
    assert.equal(binary, file);
    assert.deepEqual(argv, args);
    assert.deepEqual(options, { shell: false, stdio: "inherit" });
    return { status: 7 };
  }};
  assert.equal(runNative(args, opts),7);
  assert.equal(runNative(args, {...opts, candidates: []}),125);
  assert.equal(runNative(args, {...opts, run: () => ({status: null, signal:"SIGINT"})}),125);
  assert.deepEqual(installedPaths("win32", {LOCALAPPDATA:"relative"}), []);
  assert.deepEqual(installedPaths("win32", {ProgramData:"C:/ProgramData"}), ["C:\\ProgramData\\PuppyOne\\bin\\puppyone.exe"]);
  assert.ok(installedPaths("win32", {LOCALAPPDATA:"C:/User Data"})[0].endsWith("puppyone.exe"));
  assert.equal(installedPaths("darwin")[0],"/Applications/PuppyOne.app/Contents/MacOS/puppyone");
}
console.log("router tests passed");
