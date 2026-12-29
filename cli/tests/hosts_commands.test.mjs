import assert from "node:assert/strict";
import { PassThrough } from "node:stream";
import test from "node:test";
import { folderEntries, knownHostsLine, runTunnel, slug, sshConfig } from "../src/commands/hosts.js";

const device = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const folder = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const other = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

test("each shared folder gets a stable ssh alias; removed folders are left out", () => {
  const entries = folderEntries({ devices: [{ id: device, name: "Ada's MacBook", online: true, folders: [
    { id: folder, name: "Notes", state: "active", capabilities: ["folder.read", "folder.write", "folder.shell"] },
    { id: other, name: "Notes", state: "active", capabilities: ["folder.read"] },
    { id: "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee", name: "Old", state: "removed" },
  ] }] });
  assert.deepEqual(entries.map((entry) => entry.alias), ["po-ada-s-macbook-notes", "po-ada-s-macbook-notes-dddddddd"]);
  assert.equal(slug("文件 / Docs"), "docs");
  assert.equal(slug("文件"), "x");
});

test("the ssh config pins the device key, refuses forwarding and renews the certificate before keys load", () => {
  const [entry] = folderEntries({ devices: [{ id: device, name: "pc", folders: [{ id: folder, name: "work" }] }] });
  const config = sshConfig([entry], { cli: ["/usr/bin/node", "/opt/puppyone/bin/puppyone.js"], dir: "/home/test/.puppyone/ssh" });
  assert.match(config, /^Match host po-\* exec "\/usr\/bin\/node \/opt\/puppyone\/bin\/puppyone\.js hosts certificate %n"$/m);
  assert.ok(config.indexOf("Match host") < config.indexOf("Host po-pc-work"));
  for (const line of [`User ${folder}`, `HostKeyAlias puppyone-${device}`, "StrictHostKeyChecking yes", "IdentitiesOnly yes",
    "ForwardAgent no", "ClearAllForwardings yes", `CertificateFile /home/test/.puppyone/ssh/${device}-cert.pub`,
    `ProxyCommand /usr/bin/node /opt/puppyone/bin/puppyone.js hosts tunnel ${folder}`]) {
    assert.ok(config.includes(`  ${line}\n`), line);
  }
});

test("Match exec keeps the shell arguments inside one pair of double quotes", { skip: process.platform === "win32" }, () => {
  const config = sshConfig([], { cli: ["/opt/Node JS/node", "/opt/Puppy One/cli.js"] });
  assert.ok(config.includes(`Match host po-* exec "'/opt/Node JS/node' '/opt/Puppy One/cli.js' hosts certificate %n"`));
  const tricky = sshConfig([], { cli: ["/opt/Ada's tools/a\\b"] });
  assert.ok(tricky.includes("'/opt/Ada'$(printf '\\047')'s tools/a'$(printf '\\134')'b'"));
  assert.throws(() => sshConfig([], { cli: ['/opt/a"b/node'] }), /Match exec/);
});

test("known_hosts carries only an Ed25519 device key under the device's alias", () => {
  assert.equal(knownHostsLine(device, "ssh-ed25519 AAAAC3Nza"), `puppyone-${device} ssh-ed25519 AAAAC3Nza`);
  assert.throws(() => knownHostsLine(device, "ssh-rsa AAAA"));
  assert.throws(() => knownHostsLine("not-a-device", "ssh-ed25519 AAAA"));
});

test("the tunnel carries bytes both ways after ready, with the token as a subprotocol", async () => {
  let socket;
  class FakeSocket {
    constructor(url, protocols) {
      socket = this; this.url = url; this.protocols = protocols; this.readyState = 1; this.sent = []; this.listeners = {};
      setTimeout(() => {
        this.emit("message", { data: JSON.stringify({ type: "ready" }) });
        this.emit("message", { data: new Uint8Array([83, 83, 72]).buffer });
      }, 0);
    }
    addEventListener(type, fn) { (this.listeners[type] ??= []).push(fn); }
    emit(type, event) { for (const fn of this.listeners[type] ?? []) fn(event); }
    send(data) { this.sent.push(Buffer.from(data)); }
    close() { this.readyState = 3; this.emit("close", {}); }
  }
  const input = new PassThrough();
  const output = new PassThrough();
  const received = [];
  output.on("data", (chunk) => received.push(chunk));
  const done = runTunnel({ apiUrl: "https://qubits-api.puppyone.ai", token: "jwt", folderId: folder, WebSocketImpl: FakeSocket, input, output });
  await new Promise((resolve) => setTimeout(resolve, 10));
  input.write(Buffer.from("client"));
  await new Promise((resolve) => setTimeout(resolve, 10));
  input.end();
  await done;
  assert.equal(socket.url, `wss://qubits-api.puppyone.ai/api/v1/hosts/folders/${folder}/tunnel`);
  assert.deepEqual(socket.protocols, ["version.v1", "version.bearer.jwt"]);
  assert.equal(Buffer.concat(received).toString(), "SSH");
  assert.equal(Buffer.concat(socket.sent).toString(), "client");
});

test("a refused tunnel says why", async () => {
  class Refusing {
    constructor() { this.listeners = {}; this.readyState = 1;
      setTimeout(() => this.emit("message", { data: JSON.stringify({ type: "error", code: "device_offline" }) }), 0); }
    addEventListener(type, fn) { (this.listeners[type] ??= []).push(fn); }
    emit(type, event) { for (const fn of this.listeners[type] ?? []) fn(event); }
    send() {}
    close() { this.readyState = 3; }
  }
  await assert.rejects(runTunnel({ apiUrl: "https://x.puppyone.ai", token: "t", folderId: folder, WebSocketImpl: Refusing,
    input: new PassThrough(), output: new PassThrough() }), /offline/);
});

// --- certificates, known_hosts, the ssh command line, and the config as OpenSSH reads it ---
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { renewCertificate, sshArguments } from "../src/commands/hosts.js";

test("renewing writes the certificate and pins the device key, replacing only that device's old line", async () => {
  const dir = mkdtempSync(join(tmpdir(), "po-hosts-"));
  try {
    writeFileSync(join(dir, "known_hosts"), `puppyone-${other} ssh-ed25519 AAAAOTHER\npuppyone-${device} ssh-ed25519 AAAAOLD\n`);
    const calls = [];
    const client = { postJson: async (path, body) => { calls.push({ path, body }); return {
      certificate: "ssh-ed25519-cert-v01@openssh.com AAAACERT", host_key: "ssh-ed25519 AAAANEW" }; } };
    await renewCertificate(client, { deviceId: device }, { dir, publicKey: "ssh-ed25519 AAAAMINE" });
    assert.deepEqual(calls, [{ path: `/hosts/devices/${device}/ssh-certificate`, body: { public_key: "ssh-ed25519 AAAAMINE" } }]);
    assert.equal(readFileSync(join(dir, `${device}-cert.pub`), "utf8"), "ssh-ed25519-cert-v01@openssh.com AAAACERT\n");
    assert.equal(readFileSync(join(dir, "known_hosts"), "utf8"),
      `puppyone-${other} ssh-ed25519 AAAAOTHER\npuppyone-${device} ssh-ed25519 AAAANEW\n`);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test("hosts ssh opens a shell with a terminal, or runs one command without one", () => {
  assert.deepEqual(sshArguments("/c", "po-mac-notes"), ["-F", "/c", "-t", "po-mac-notes"]);
  assert.deepEqual(sshArguments("/c", "po-mac-notes", ["git", "status"]), ["-F", "/c", "po-mac-notes", "git", "status"]);
});

const hasSsh = spawnSync("which", ["ssh"]).status === 0;
test("OpenSSH reads the config: it renews the certificate first, even from a path with spaces, and keeps every setting", { skip: !hasSsh }, () => {
  const dir = mkdtempSync(join(tmpdir(), "po hosts "));
  try {
    // Exercise both OpenSSH's parser and the shell, including repeated apostrophes.
    const script = join(dir, "Ada's 'fake' cli.mjs");
    writeFileSync(script, `import { appendFileSync } from "node:fs"; appendFileSync(${JSON.stringify(join(dir, "calls"))}, process.argv.slice(2).join(" ") + "\\n");\n`);
    chmodSync(script, 0o755);
    const [entry] = folderEntries({ devices: [{ id: device, name: "Studio Mac", folders: [{ id: folder, name: "notes" }] }] });
    const file = join(dir, "config");
    writeFileSync(file, sshConfig([entry], { cli: [process.execPath, script], dir }));
    const effective = execFileSync("ssh", ["-G", "-F", file, entry.alias], { encoding: "utf8" }).toLowerCase();
    assert.equal(readFileSync(join(dir, "calls"), "utf8").trim().split("\n")[0], `hosts certificate ${entry.alias}`);
    for (const line of [`user ${folder}`, `hostkeyalias puppyone-${device}`, "stricthostkeychecking true", "identitiesonly yes",
      "forwardagent no", "forwardx11 no", "clearallforwardings yes"]) {
      assert.ok(effective.includes(`\n${line}\n`), line);
    }
    assert.ok(effective.includes(`proxycommand ${process.execPath.toLowerCase()} "${script.toLowerCase()}" hosts tunnel ${folder}`)
      || effective.includes(`proxycommand ${process.execPath.toLowerCase()} ${script.toLowerCase()} hosts tunnel ${folder}`));
    assert.ok(existsSync(join(dir, "calls")));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
