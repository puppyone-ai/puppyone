import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import net from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";

import { runApp } from "../src/app/cli.js";
import { CLI_LAUNCH_ARGUMENT, macUserDataPath, resolveEndpoint } from "../src/app/contract.js";
import { runCheck } from "../src/app/check.js";
import { openHelp, runOpen } from "../src/app/open.js";
import { showIntro } from "../src/app/intro.js";

// ── Fixtures ─────────────────────────────────────────────────

const EXTENSIONS = [".csv", ".htm", ".html", ".markdown", ".md", ".mdx"];
const uid = process.getuid();

function capture() {
  let output = "";
  return {
    isTTY: false,
    write(value) { output += value; },
    get output() { return output; },
    json() { return JSON.parse(output); },
  };
}

function plist({ bundleId = "ai.puppyone.desktop", version = "0.4.1", cli = true, userDataName = "puppyone" } = {}) {
  return {
    CFBundleIdentifier: bundleId,
    CFBundleName: "PuppyOne",
    CFBundleShortVersionString: version,
    ...(cli ? {
      PuppyOneCliProtocol: 1,
      PuppyOneCliUserDataName: userDataName,
      PuppyOneOpenExtensions: EXTENSIONS,
      PuppyOneOpenMaxBytes: 1024,
    } : {}),
  };
}

/** A fake machine: app bundles read through plutil, and `open` recorded. */
function machine({ apps = {}, onOpen = async () => ({ code: 0, stderr: "", stdout: "" }) } = {}) {
  const opened = [];
  const runCommand = async (command, args) => {
    if (command === "/usr/bin/plutil") {
      const plistPath = args.at(-1);
      const appPath = plistPath.replace(/\/Contents\/Info\.plist$/, "");
      const info = apps[appPath];
      if (!info) return { code: 1, stderr: "no such file", stdout: "" };
      if (args[0] === "-convert") return { code: 0, stderr: "", stdout: JSON.stringify(info) };
      const value = info[args[1]];
      return value === undefined ? { code: 1, stderr: "", stdout: "" } : { code: 0, stderr: "", stdout: JSON.stringify(value) };
    }
    if (command === "/usr/bin/open") {
      opened.push(args);
      return onOpen(args);
    }
    throw new Error(`unexpected command ${command}`);
  };
  return { runCommand, opened };
}

/** A PuppyOne listening on a socket, answering with `answer(request)`. */
async function listen(endpoint, answer) {
  await mkdir(path.dirname(endpoint), { recursive: true, mode: 0o700 });
  const requests = [];
  const server = net.createServer((socket) => {
    let data = "";
    socket.setEncoding("utf8");
    socket.on("data", async (chunk) => {
      data += chunk;
      if (!data.includes("\n")) return;
      const request = JSON.parse(data.slice(0, data.indexOf("\n")));
      requests.push(request);
      const response = await answer(request);
      if (typeof response === "string") socket.end(response);
      else socket.end(`${JSON.stringify(response)}\n`);
    });
  });
  await new Promise((resolve) => server.listen(endpoint, resolve));
  return { requests, close: () => new Promise((resolve) => server.close(resolve)) };
}

const app = { name: "PuppyOne", version: "0.4.1", channel: "stable" };
const hello = { ok: true, protocol: 1, minProtocol: 1, app, open: { extensions: EXTENSIONS, maxBytes: 1024 } };
/** Answers like PuppyOne: every path opens, unless `status` says otherwise. */
const puppyone = (status = () => ({ status: "opened" })) => (request) => {
  if (request.type === "hello") return hello;
  return {
    ok: true, protocol: 1, minProtocol: 1, app,
    results: request.paths.map((requested) => ({
      path: requested,
      kind: requested.endsWith("folder") ? "folder" : "file",
      window: requested.endsWith("folder") ? "project" : "file",
      ...status(requested),
    })),
  };
};

/** A home directory with Applications, a project folder, and the stable endpoint. */
async function withHome(run) {
  const home = await mkdtemp(path.join("/tmp", "po-cli-"));
  const work = path.join(home, "work");
  await mkdir(path.join(work, "folder"), { recursive: true });
  await writeFile(path.join(work, "notes.md"), "# Notes\n");
  await writeFile(path.join(work, "data.csv"), "a,b\n");
  await writeFile(path.join(work, "main.py"), "print(1)\n");
  await writeFile(path.join(work, "big.md"), "x".repeat(2048));
  const stableApp = path.join(home, "Applications", "PuppyOne.app");
  const endpoint = resolveEndpoint({ userDataPath: macUserDataPath("puppyone", home), uid });
  const closers = [];
  try {
    await run({
      home,
      work,
      stableApp,
      endpoint,
      listen: async (answer, at = endpoint) => {
        const server = await listen(at, answer);
        closers.push(server.close);
        return server;
      },
      options: (overrides = {}) => ({
        environment: {},
        platform: "darwin",
        homeDirectory: home,
        uid,
        applicationDirectories: [path.join(home, "Applications")],
        workingDirectory: work,
        sleep: (ms) => new Promise((resolve) => setTimeout(resolve, Math.min(ms, 20))),
        ...overrides,
      }),
    });
  } finally {
    for (const close of closers) await close();
    await rm(home, { recursive: true, force: true });
  }
}

async function open(argv, options) {
  const stdout = capture();
  const stderr = capture();
  const code = await runOpen(argv, { ...options, stdout, stderr });
  return { code, stdout, stderr };
}

// ── puppyone open: a running PuppyOne ────────────────────────

await withHome(async ({ work, stableApp, listen: serve, options }) => {
  const { runCommand, opened } = machine({ apps: { [stableApp]: plist() } });
  const server = await serve(puppyone());

  const file = await open(["notes.md"], options({ runCommand }));
  assert.equal(file.code, 0);
  assert.equal(file.stdout.output, "Opened notes.md in PuppyOne\n");
  assert.equal(file.stderr.output, "");
  assert.deepEqual(server.requests.at(-1), {
    protocol: 1, type: "open", paths: [path.join(work, "notes.md")], activate: true,
  });
  assert.deepEqual(opened, [], "a running PuppyOne is not started again");

  const background = await open(["--background", "data.csv"], options({ runCommand }));
  assert.equal(background.stdout.output, "Opened data.csv in PuppyOne in the background\n");
  assert.equal(server.requests.at(-1).activate, false);

  const here = await open([".", "folder/"], options({ runCommand }));
  assert.equal(here.stdout.output, "Opened work in PuppyOne\nOpened folder in PuppyOne\n", "a folder reads as its name");

  const json = await open(["--json", "folder", "notes.md"], options({ runCommand }));
  assert.equal(json.code, 0);
  assert.deepEqual(json.stdout.json(), {
    success: true,
    app,
    results: [
      { path: path.join(work, "folder"), status: "opened", kind: "folder", window: "project" },
      { path: path.join(work, "notes.md"), status: "opened", kind: "file", window: "file" },
    ],
  });
});

await withHome(async ({ stableApp, listen: serve, options }) => {
  const { runCommand } = machine({ apps: { [stableApp]: plist() } });
  await serve(puppyone(() => ({ status: "focused" })));
  const focused = await open(["notes.md"], options({ runCommand }));
  assert.equal(focused.code, 0);
  assert.equal(focused.stdout.output, "notes.md is already open in PuppyOne\n");
});

// ── puppyone open: starting PuppyOne ─────────────────────────

await withHome(async ({ stableApp, endpoint, listen: serve, options }) => {
  let server;
  const { runCommand, opened } = machine({
    apps: { [stableApp]: plist() },
    onOpen: async () => {
      // PuppyOne starts listening a moment after LaunchServices returns.
      setTimeout(async () => { server = await serve(puppyone()); }, 60);
      return { code: 0, stderr: "", stdout: "" };
    },
  });
  const result = await open(["--background", "notes.md"], options({ runCommand }));
  assert.equal(result.code, 0);
  assert.deepEqual(opened, [["-g", "-a", stableApp, "--args", CLI_LAUNCH_ARGUMENT]]);
  assert.equal(server.requests.length, 1);
  assert.equal(server.requests[0].activate, false);
  assert.ok(endpoint.endsWith(path.join("puppyone", "cli", "control.sock")));
});

// A socket file left by a crashed run is not a running PuppyOne.
await withHome(async ({ stableApp, endpoint, options }) => {
  await mkdir(path.dirname(endpoint), { recursive: true });
  await writeFile(endpoint, "stale");
  const { runCommand, opened } = machine({ apps: { [stableApp]: plist() } });
  const result = await open(["--json", "notes.md"], options({ runCommand, launchTimeoutMs: 100 }));
  assert.deepEqual(opened, [["-a", stableApp, "--args", CLI_LAUNCH_ARGUMENT]]);
  assert.equal(result.code, 1);
  assert.equal(result.stdout.json().error.code, "APP_TIMEOUT");
});

await withHome(async ({ stableApp, options }) => {
  const { runCommand } = machine({
    apps: { [stableApp]: plist() },
    onOpen: async () => ({ code: 1, stderr: "LSOpenURLsWithRole() failed", stdout: "" }),
  });
  const result = await open(["notes.md"], options({ runCommand }));
  assert.equal(result.code, 1);
  assert.match(result.stderr.output, /^Error: macOS could not start PuppyOne: LSOpenURLsWithRole\(\) failed\n/);
});

// ── puppyone open: refused before anything starts ───────────

await withHome(async ({ stableApp, listen: serve, options }) => {
  const { runCommand, opened } = machine({ apps: { [stableApp]: plist() } });
  const server = await serve(puppyone());
  const cases = [
    [["main.py"], 4, "UNSUPPORTED_TYPE", /^Error: PuppyOne can't open main\.py\.\nHint: It opens Markdown, CSV and HTML files, and folders\.\n$/],
    [["big.md"], 4, "FILE_TOO_LARGE", /Hint: PuppyOne opens files up to 1 KB\./],
    [["missing.md"], 4, "PATH_NOT_FOUND", /missing\.md does not exist/],
    // One bad path stops the whole request.
    [["notes.md", "main.py"], 4, "UNSUPPORTED_TYPE", /main\.py/],
    [["--bogus"], 2, "USAGE", /Unknown option: --bogus/],
    [Array.from({ length: 33 }, () => "notes.md"), 2, "USAGE", /up to 32 paths/],
  ];
  for (const [argv, exitCode, code, message] of cases) {
    const human = await open(argv, options({ runCommand }));
    assert.equal(human.code, exitCode, argv.join(" "));
    assert.match(human.stderr.output, message);
    assert.equal(human.stdout.output, "");
    const json = await open(["--json", ...argv], options({ runCommand }));
    assert.equal(json.stdout.json().error.code, code);
    assert.equal(json.stdout.json().success, false);
  }
  assert.equal(server.requests.length, 0, "nothing was sent");
  assert.deepEqual(opened, [], "nothing was started");
});

await withHome(async ({ stableApp, options }) => {
  const { runCommand, opened } = machine();
  const missing = await open(["--json", "notes.md"], options({ runCommand }));
  assert.equal(missing.code, 3);
  assert.deepEqual(missing.stdout.json(), {
    success: false,
    error: { code: "APP_NOT_INSTALLED", message: "PuppyOne is not installed." },
    hint: "Download it from https://www.puppyone.ai/download",
    url: "https://www.puppyone.ai/download",
  });

  const old = machine({ apps: { [stableApp]: plist({ version: "0.4.0", cli: false }) } });
  const outdated = await open(["notes.md"], options({ runCommand: old.runCommand }));
  assert.equal(outdated.code, 3);
  assert.match(outdated.stderr.output, /^Error: PuppyOne 0\.4\.0 can't open files from the command line\.\nHint: Use PuppyOne > Check for Updates…/);

  // Another app may take the name; only PuppyOne's identity counts.
  const impostor = machine({ apps: { [stableApp]: plist({ bundleId: "com.example.other" }) } });
  assert.equal((await open(["notes.md"], options({ runCommand: impostor.runCommand }))).code, 3);

  const linux = await open(["notes.md"], options({ runCommand, platform: "linux" }));
  assert.equal(linux.code, 3);
  assert.match(linux.stderr.output, /not available on linux/);
  assert.deepEqual([...opened, ...old.opened, ...impostor.opened], []);
});

// ── puppyone open: PuppyOne's answers ────────────────────────

await withHome(async ({ work, stableApp, listen: serve, options }) => {
  const { runCommand } = machine({ apps: { [stableApp]: plist() } });
  await serve(puppyone((requested) => (requested.endsWith("data.csv")
    ? { status: "rejected", error: { code: "OPEN_FAILED", message: "Permission denied." } }
    : { status: "opened" })));
  const human = await open(["notes.md", "data.csv"], options({ runCommand }));
  assert.equal(human.code, 4);
  assert.equal(human.stdout.output, "Opened notes.md in PuppyOne\n");
  assert.equal(human.stderr.output, "Error: Permission denied.\n");

  const json = await open(["--json", "notes.md", "data.csv"], options({ runCommand }));
  assert.equal(json.code, 4);
  const payload = json.stdout.json();
  assert.equal(payload.success, false);
  assert.deepEqual(payload.error, { code: "OPEN_FAILED", message: "Permission denied.", path: path.join(work, "data.csv") });
  assert.deepEqual(payload.results.map((result) => result.status), ["opened", "rejected"]);
});

for (const [answer, exitCode, code] of [
  [{ ok: false, error: { code: "PROTOCOL_UNSUPPORTED", message: "" }, protocol: 3, minProtocol: 2 }, 3, "CLI_UPDATE_REQUIRED"],
  [{ ok: false, error: { code: "PROTOCOL_UNSUPPORTED", message: "" }, protocol: 0, minProtocol: 0 }, 3, "APP_UPDATE_REQUIRED"],
  [{ ok: false, error: { code: "BAD_REQUEST", message: "Send absolute paths." } }, 1, "APP_ERROR"],
  [{ ok: true, results: [] }, 1, "APP_ERROR"],
  ["not json\n", 1, "APP_ERROR"],
]) {
  await withHome(async ({ stableApp, listen: serve, options }) => {
    const { runCommand } = machine({ apps: { [stableApp]: plist() } });
    await serve(() => answer);
    const result = await open(["--json", "notes.md"], options({ runCommand }));
    assert.equal(result.code, exitCode, JSON.stringify(answer));
    assert.equal(result.stdout.json().error.code, code);
  });
}

// ── puppyone open: inside a PuppyOne terminal ────────────────

await withHome(async ({ home, work, listen: serve, options }) => {
  // The hosting app may be any channel, on any platform.
  const hosted = path.join(home, "hosted", "cli", "control.sock");
  const server = await serve(puppyone(), hosted);
  const { runCommand, opened } = machine();
  const result = await open(["notes.md"], options({
    runCommand,
    platform: "linux",
    environment: { PUPPYONE_CLI_ENDPOINT: hosted },
  }));
  assert.equal(result.code, 0);
  assert.deepEqual(server.requests.map((request) => request.type), ["hello", "open"]);
  assert.deepEqual(server.requests[1].paths, [path.join(work, "notes.md")]);
  assert.deepEqual(opened, []);

  // The hosting app's own declaration decides, before anything is sent.
  assert.equal((await open(["main.py"], options({ runCommand, environment: { PUPPYONE_CLI_ENDPOINT: hosted } }))).code, 4);
  assert.deepEqual(server.requests.map((request) => request.type), ["hello", "open", "hello"]);
});

await withHome(async ({ home, stableApp, listen: serve, options }) => {
  // A terminal that outlived its PuppyOne falls back to the installed app.
  const { runCommand } = machine({ apps: { [stableApp]: plist() } });
  const server = await serve(puppyone());
  const result = await open(["notes.md"], options({
    runCommand,
    environment: { PUPPYONE_CLI_ENDPOINT: path.join(home, "gone.sock") },
  }));
  assert.equal(result.code, 0);
  assert.equal(server.requests.length, 1);
});

await withHome(async ({ home, listen: serve, options }) => {
  // PUPPYONE_APP_PATH names the hosting app, here the Internal channel.
  const internalApp = path.join(home, "Elsewhere", "PuppyOne Internal.app");
  const internalEndpoint = resolveEndpoint({ userDataPath: macUserDataPath("puppyone-internal", home), uid });
  const server = await serve(puppyone(), internalEndpoint);
  const { runCommand } = machine({
    apps: { [internalApp]: plist({ bundleId: "ai.puppyone.desktop.internal", userDataName: "puppyone-internal" }) },
  });
  const result = await open(["notes.md"], options({ runCommand, environment: { PUPPYONE_APP_PATH: internalApp } }));
  assert.equal(result.code, 0);
  assert.equal(server.requests.length, 1);
});

// ── puppyone open without a path ─────────────────────────────

await withHome(async ({ stableApp, options }) => {
  const { runCommand, opened } = machine({ apps: { [stableApp]: plist({ cli: false }) } });
  const result = await open([], options({ runCommand }));
  assert.equal(result.code, 0);
  assert.equal(result.stdout.output, "Opened PuppyOne\n");
  assert.deepEqual(opened, [["-a", stableApp]]);
});

{
  const help = capture();
  assert.equal(await runOpen(["--help"], { stdout: help }), 0);
  assert.equal(help.output, openHelp());
  assert.match(openHelp(), /--background/);
}

// ── puppyone check ──────────────────────────────────────────

async function check(argv, options) {
  const stdout = capture();
  const stderr = capture();
  const code = await runCheck(argv, { ...options, architecture: "arm64", stdout, stderr });
  return { code, stdout, stderr };
}

await withHome(async ({ stableApp, listen: serve, options }) => {
  const { runCommand, opened } = machine({ apps: { [stableApp]: plist() } });
  const notRunning = await check(["--json"], options({ runCommand }));
  assert.equal(notRunning.code, 0, "an installed PuppyOne that is not running is ready");
  assert.deepEqual(notRunning.stdout.json().app, {
    installed: true,
    path: stableApp,
    name: "PuppyOne",
    version: "0.4.1",
    channel: "stable",
    running: false,
    protocol: 1,
    open: { extensions: EXTENSIONS, maxBytes: 1024 },
  });

  await serve(puppyone());
  const running = await check([], options({ runCommand }));
  assert.equal(running.code, 0);
  assert.match(running.stdout.output, /PuppyOne      0\.4\.1 \(stable\), .*PuppyOne\.app, running\n/);
  assert.match(running.stdout.output, /up to 1 KB\nReady\n$/);
  assert.deepEqual(opened, [], "check never starts PuppyOne");
});

await withHome(async ({ stableApp, options }) => {
  const old = machine({ apps: { [stableApp]: plist({ version: "0.4.0", cli: false }) } });
  const outdated = await check(["--json"], options({ runCommand: old.runCommand }));
  assert.equal(outdated.code, 3);
  assert.equal(outdated.stdout.json().ready, false);
  assert.equal(outdated.stdout.json().success, true);
  assert.equal(outdated.stdout.json().problems[0].code, "APP_UPDATE_REQUIRED");

  const none = await check([], options({ runCommand: machine().runCommand }));
  assert.equal(none.code, 3);
  assert.match(none.stdout.output, /PuppyOne      not installed\nNot ready: PuppyOne is not installed\.\nHint: Download it from https:\/\/www\.puppyone\.ai\/download\n$/);

  const linux = await check(["--json"], options({ runCommand: machine().runCommand, platform: "linux" }));
  assert.equal(linux.stdout.json().problems[0].code, "PLATFORM_UNSUPPORTED");

  assert.equal((await check(["--bogus"], options())).code, 2);
});

await withHome(async ({ home, listen: serve, options }) => {
  const hosted = path.join(home, "hosted.sock");
  await serve(() => ({ ok: false, error: { code: "PROTOCOL_UNSUPPORTED", message: "" }, protocol: 2, minProtocol: 2, app }), hosted);
  const result = await check(["--json"], options({ platform: "linux", environment: { PUPPYONE_CLI_ENDPOINT: hosted } }));
  assert.equal(result.code, 3);
  assert.equal(result.stdout.json().problems[0].code, "CLI_UPDATE_REQUIRED");
});

// ── puppyone ─────────────────────────────────────────────────

await withHome(async ({ stableApp, options }) => {
  const { runCommand, opened } = machine({ apps: { [stableApp]: plist({ cli: false }) } });
  const intros = [];
  const introRunner = async ({ mode }) => { intros.push(mode); };
  assert.equal(await runApp(["--no-intro"], options({ runCommand, introRunner })), 0);
  assert.deepEqual(opened, [["-a", stableApp]]);
  assert.deepEqual(intros, ["never"]);

  const stderr = capture();
  const empty = machine();
  assert.equal(await runApp([], options({ runCommand: empty.runCommand, introRunner, stderr })), 3);
  assert.match(stderr.output, /PuppyOne is not installed\.\nHint: Download it from https:\/\/www\.puppyone\.ai\/download/);
  assert.deepEqual(intros, ["never"], "no intro when there is nothing to open");
  assert.deepEqual(empty.opened, []);

  assert.equal(await runApp([], options({ runCommand, introRunner, platform: "linux", stderr: capture() })), 3);
  assert.equal(await runApp(["--bogus"], options({ runCommand, introRunner, stderr: capture() })), 2);
});

// ── Intro ────────────────────────────────────────────────────

{
  const stateDirectory = await mkdtemp(
    path.join(tmpdir(), "puppyone-intro-test-"),
  );
  let bannerCalls = 0;
  const stdout = {
    isTTY: true,
    write() {},
  };
  const showBannerImpl = async ({ tagline, stdout: bannerStdout }) => {
    bannerCalls += 1;
    assert.equal(tagline, "Opening PuppyOne");
    assert.equal(bannerStdout, stdout);
    return true;
  };

  try {
    assert.equal(await showIntro({
      environment: {},
      showBannerImpl,
      stateDirectory,
      stdout,
      versionNumber: "0.3.0-test",
    }), true);
    assert.equal(await showIntro({
      environment: {},
      showBannerImpl,
      stateDirectory,
      stdout,
      versionNumber: "0.3.0-test",
    }), false);
    assert.equal(bannerCalls, 1);

    assert.equal(await showIntro({
      environment: {},
      mode: "always",
      showBannerImpl,
      stateDirectory,
      stdout,
      versionNumber: "0.3.0-test",
    }), true);
    assert.equal(bannerCalls, 2);

    assert.equal(await showIntro({
      environment: { PUPPYONE_INTRO: "never" },
      showBannerImpl,
      stateDirectory,
      stdout,
      versionNumber: "0.3.1-test",
    }), false);
    assert.equal(bannerCalls, 2);
  } finally {
    await rm(stateDirectory, { recursive: true, force: true });
  }
}

{
  let bannerCalled = false;
  assert.equal(await showIntro({
    environment: {},
    showBannerImpl: async () => {
      bannerCalled = true;
      return true;
    },
    stdout: {
      isTTY: false,
      write() {},
    },
  }), false);
  assert.equal(bannerCalled, false);

  assert.equal(await showIntro({
    environment: {},
    mode: "always",
    showBannerImpl: async () => {
      throw new Error("terminal rendering failed");
    },
    stdout: {
      isTTY: true,
      write() {},
    },
  }), false);
}

console.log("app CLI tests passed");
