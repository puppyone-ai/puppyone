/**
 * `puppyone hosts`: reach folders on your own computers with standard SSH.
 *
 * The SSH session ends on the computer that shares the folder (its PuppyOne
 * Host service). PuppyOne Cloud only relays the bytes through a tunnel and
 * issues a five-minute certificate for your key; the computer checks it, its
 * own consent for the folder and runs everything in the folder sandbox.
 *
 *   puppyone hosts ls                    your computers and their folders
 *   puppyone hosts ssh-config            write ~/.puppyone/ssh/config (Include it from ~/.ssh/config)
 *   puppyone hosts ssh <name> [-- cmd]   ssh to a folder (an Agent can run commands this way)
 *   puppyone hosts certificate <name>    renew the certificate (ssh does this itself through the config)
 *   puppyone hosts tunnel <folder-id>    the ProxyCommand: stdin/stdout <-> the folder's tunnel
 */
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync, chmodSync } from "node:fs";
import { join } from "node:path";
import { createClient } from "../api.js";
import { CONFIG_DIR, resolveAuth } from "../config.js";
import { createOutput } from "../output.js";
import { withErrors } from "../helpers.js";

export const SSH_DIR = join(CONFIG_DIR, "ssh");
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
const PREFIX = "po-";

/** A stable, shell- and ssh_config-safe alias for one folder: po-<computer>-<folder>. */
export function slug(value) {
  return String(value).toLowerCase().normalize("NFKD").replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 32) || "x";
}

export function folderEntries(catalog) {
  const entries = [];
  const used = new Set();
  for (const device of catalog?.devices ?? []) {
    for (const folder of device.folders ?? []) {
      if (folder.state && folder.state !== "active") continue;
      let alias = `${PREFIX}${slug(device.name)}-${slug(folder.name)}`;
      if (used.has(alias)) alias = `${alias}-${folder.id.slice(0, 8)}`;
      used.add(alias);
      entries.push({ alias, deviceId: device.id, deviceName: device.name, folderId: folder.id, folderName: folder.name,
        online: device.online === true, capabilities: folder.capabilities ?? [] });
    }
  }
  return entries;
}

const plainArg = /^[A-Za-z0-9_./:@%+=-]+$/;
const quote = (value) => (plainArg.test(value) ? value : `"${String(value).replace(/(["\\])/g, "\\$1")}"`);

// Older OpenSSH versions stop parsing Match exec at the first inner double
// quote, even when escaped. Use shell single quotes inside the config string.
function matchArg(value) {
  if (process.platform === "win32") return quote(value).replace(/"/g, '\\"');
  if (/["\r\n]/.test(value)) throw new Error("OpenSSH Match exec cannot represent this CLI path.");
  if (plainArg.test(value)) return value;
  // OpenSSH releases disagree on how many backslashes survive before a
  // quote. Keep path text single-quoted and emit only these two fixed bytes
  // with the shell's printf. No user input becomes a format string.
  const literal = String(value).replace(/['\\]/g, ch =>
    ch === "'" ? "'$(printf '\\047')'" : "'$(printf '\\134')'");
  return "'" + literal + "'";
}

/** The ssh_config for every folder. `cli` is how ssh should run this CLI. */
export function sshConfig(entries, { cli, dir = SSH_DIR }) {
  const command = cli.map(quote).join(" ");
  const lines = [
    "# Written by `puppyone hosts ssh-config`. Include it from ~/.ssh/config:",
    `#   Include ${dir}/config`,
    "",
    // Evaluated while ssh reads its config, before it loads keys: a fresh certificate every time.
    `Match host ${PREFIX}* exec "${cli.map(matchArg).join(" ")} hosts certificate %n"`,
    "",
  ];
  for (const entry of entries) {
    lines.push(`Host ${entry.alias}`,
      `  # ${entry.folderName} on ${entry.deviceName}`,
      `  User ${entry.folderId}`,
      `  HostName ${entry.deviceId}.devices.puppyone`,
      `  HostKeyAlias puppyone-${entry.deviceId}`,
      `  UserKnownHostsFile ${quote(`${dir}/known_hosts`)}`,
      "  StrictHostKeyChecking yes",
      // Quoted: a home directory may contain spaces.
      `  IdentityFile ${quote(`${dir}/id_ed25519`)}`,
      `  CertificateFile ${quote(`${dir}/${entry.deviceId}-cert.pub`)}`,
      "  IdentitiesOnly yes",
      "  ForwardAgent no",
      "  ForwardX11 no",
      "  ClearAllForwardings yes",
      `  ProxyCommand ${command} hosts tunnel ${entry.folderId}`,
      "");
  }
  return lines.join("\n");
}

/** The device's registered key, as known_hosts pins it (never trust on first use). */
export function knownHostsLine(deviceId, hostKey) {
  if (!UUID.test(deviceId) || !/^ssh-ed25519 [A-Za-z0-9+/=]+$/.test(String(hostKey).trim())) throw new Error("Invalid host key.");
  return `puppyone-${deviceId} ${String(hostKey).trim()}`;
}

/** The ssh command line for `hosts ssh`: a shell (with a terminal) or one command. */
export function sshArguments(configFile, alias, command = []) {
  return ["-F", configFile, ...(command.length ? [] : ["-t"]), alias, ...command];
}

function cliCommand() {
  // The same Node and entry point that is running now, so ssh finds this CLI without PATH.
  return [process.execPath, process.argv[1]];
}

function ensureKey() {
  mkdirSync(SSH_DIR, { recursive: true, mode: 0o700 });
  try { chmodSync(SSH_DIR, 0o700); } catch { /* best effort */ }
  const key = join(SSH_DIR, "id_ed25519");
  if (!existsSync(key)) {
    const made = spawnSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", "puppyone hosts", "-f", key]);
    if (made.status !== 0) throw new Error("ssh-keygen is required (it ships with OpenSSH).");
  }
  return { key, publicKey: readFileSync(`${key}.pub`, "utf8").trim().split(/\s+/).slice(0, 2).join(" ") };
}

async function catalog(client) {
  return client.getJson("/hosts");
}

function resolveEntry(entries, name) {
  const entry = entries.find((item) => item.alias === name || item.folderId === name);
  if (!entry) throw new Error(`No shared folder named ${name}. Run \`puppyone hosts ls\`.`);
  return entry;
}

/** Fresh certificate for the folder's computer, and its pinned host key. */
export async function renewCertificate(client, entry, { dir = SSH_DIR, publicKey } = {}) {
  const issued = await client.postJson(`/hosts/devices/${entry.deviceId}/ssh-certificate`, { public_key: publicKey });
  writeFileSync(join(dir, `${entry.deviceId}-cert.pub`), `${issued.certificate.trim()}\n`, { mode: 0o600 });
  const knownHosts = join(dir, "known_hosts");
  const line = knownHostsLine(entry.deviceId, issued.host_key);
  const existing = existsSync(knownHosts) ? readFileSync(knownHosts, "utf8").split("\n").filter(Boolean) : [];
  const kept = existing.filter((item) => !item.startsWith(`puppyone-${entry.deviceId} `));
  writeFileSync(knownHosts, `${[...kept, line].join("\n")}\n`, { mode: 0o600 });
  return issued;
}

/** stdin/stdout <-> the folder's tunnel. Bytes only: the SSH session inside is end to end. */
export async function runTunnel({ apiUrl, token, folderId, WebSocketImpl = globalThis.WebSocket,
  input = process.stdin, output = process.stdout }) {
  if (!UUID.test(folderId)) throw new Error("Invalid folder.");
  const url = new URL(`/api/v1/hosts/folders/${folderId}/tunnel`, apiUrl.replace(/\/+$/, "").replace(/\/api\/v1$/, ""));
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  const ws = new WebSocketImpl(url.toString(), ["version.v1", `version.bearer.${token}`]);
  ws.binaryType = "arraybuffer";
  return new Promise((resolve, reject) => {
    let ready = false;
    ws.addEventListener("message", (event) => {
      if (typeof event.data === "string") {
        let frame = null;
        try { frame = JSON.parse(event.data); } catch { /* not a control frame */ }
        if (!ready && frame?.type === "ready") {
          ready = true;
          input.on("data", (chunk) => { if (ws.readyState === 1) ws.send(chunk); });
          input.on("end", () => ws.close());
          input.resume?.();
        } else if (!ready) {
          reject(new Error(frame?.code === "device_offline" ? "That computer is offline."
            : `The tunnel was refused (${frame?.code ?? "unknown"}).`));
          ws.close();
        }
        return;
      }
      output.write(Buffer.from(event.data));
    });
    ws.addEventListener("close", () => (ready ? resolve() : reject(new Error("The tunnel closed."))));
    ws.addEventListener("error", () => { if (!ready) reject(new Error("Cannot reach PuppyOne.")); });
  });
}

export function registerHosts(program) {
  const hosts = program.command("hosts").description("Folders on your own computers, over SSH");

  hosts.command("ls").description("Your computers and the folders they share")
    .action(withErrors(async (_opts, cmd) => {
      const out = createOutput(cmd);
      const entries = folderEntries(await catalog(createClient(cmd)));
      out.table(entries.map((entry) => ({ name: entry.alias, computer: entry.deviceName, folder: entry.folderName,
        online: entry.online ? "yes" : "no",
        run: entry.capabilities.includes("folder.shell") ? "commands" : entry.capabilities.includes("folder.write") ? "edit" : "read" })),
      [{ key: "name", label: "NAME" }, { key: "computer", label: "COMPUTER" }, { key: "folder", label: "FOLDER" },
        { key: "online", label: "ONLINE" }, { key: "run", label: "ALLOWS" }]);
      out.success({ folders: entries });
    }));

  hosts.command("ssh-config").description("Write ~/.puppyone/ssh/config for every shared folder")
    .action(withErrors(async (_opts, cmd) => {
      const out = createOutput(cmd);
      ensureKey();
      const entries = folderEntries(await catalog(createClient(cmd)));
      const file = join(SSH_DIR, "config");
      writeFileSync(file, sshConfig(entries, { cli: cliCommand() }), { mode: 0o600 });
      out.info(`Wrote ${file} (${entries.length} folders). Add to ~/.ssh/config:  Include ${file}`);
      out.success({ config: file, hosts: entries.map((entry) => entry.alias) });
    }));

  hosts.command("certificate").description("Renew the SSH certificate for a folder's computer (used by ssh)")
    .argument("<name>", "folder name from `puppyone hosts ls`, or its id")
    .action(withErrors(async (name, _opts, cmd) => {
      const client = createClient(cmd);
      const entry = resolveEntry(folderEntries(await catalog(client)), name);
      await renewCertificate(client, entry, { publicKey: ensureKey().publicKey });
    }));

  hosts.command("tunnel").description("ProxyCommand: connect stdin/stdout to a folder's tunnel")
    .argument("<folder-id>", "the folder id")
    .action(withErrors(async (folderId, _opts, cmd) => {
      const client = createClient(cmd);
      await catalog(client); // refreshes an expiring session first
      const { apiUrl, apiKey } = resolveAuth(cmd);
      await runTunnel({ apiUrl, token: apiKey, folderId });
    }));

  hosts.command("ssh").description("ssh to a shared folder; anything after -- runs there")
    .argument("<name>", "folder name from `puppyone hosts ls`")
    .argument("[command...]", "command to run in the folder")
    .action(withErrors(async (name, command, _opts, cmd) => {
      const client = createClient(cmd);
      const entries = folderEntries(await catalog(client));
      const entry = resolveEntry(entries, name);
      const { publicKey } = ensureKey();
      const file = join(SSH_DIR, "config");
      writeFileSync(file, sshConfig(entries, { cli: cliCommand() }), { mode: 0o600 });
      await renewCertificate(client, entry, { publicKey });
      const child = spawn("ssh", sshArguments(file, entry.alias, command), { stdio: "inherit" });
      await new Promise((resolve) => child.on("exit", (code) => { process.exitCode = code ?? 1; resolve(); }));
    }));
}
