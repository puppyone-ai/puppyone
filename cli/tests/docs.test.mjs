import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { createCloudProgram } from "../src/cloud/program.js";
import { checkHelp } from "../src/app/check.js";
import { openHelp } from "../src/app/open.js";
import { rootHelp } from "../src/router.js";

const testsDirectory = path.dirname(fileURLToPath(import.meta.url));
const repositoryRoot = path.resolve(testsDirectory, "..");
const read = (relativePath) => (
  fs.readFileSync(path.join(repositoryRoot, relativePath), "utf8")
);

const readme = read("README.md");
const commandReference = read("docs/command-reference.md");
const packageManifest = JSON.parse(read("package.json"));
const markdownFiles = [
  "README.md",
  "SECURITY.md",
  ...fs.readdirSync(path.join(repositoryRoot, "docs"))
    .filter((filename) => filename.endsWith(".md"))
    .map((filename) => path.join("docs", filename)),
];

assert.match(readme, /npm install --global puppyone/);
assert.match(readme, /^puppyone$/m);
assert.match(readme, /npx --yes puppyone@latest/);
assert.ok(packageManifest.files.includes("docs/"));

assert.match(openHelp(), /puppyone open \[options\] \[--\] \[path\.\.\.\]/);
assert.match(commandReference, /puppyone open \[options\] \[--\] \[path\.\.\.\]/);
assert.match(readme, /puppyone open report\.md/);
assert.match(checkHelp(), /puppyone check/);
for (const documentation of [readme, commandReference, read("docs/getting-started.md")]) {
  assert.match(documentation, /puppyone check/);
  assert.match(documentation, /--background/);
  // The CLI points at the website installer and never installs PuppyOne itself.
  assert.match(documentation, /https:\/\/www\.puppyone\.ai\/download/);
  assert.doesNotMatch(documentation, /downloads\.puppyone\.ai|installs it into/);
}
for (const documentation of [readme, commandReference, read("docs/getting-started.md")]) {
  assert.match(documentation, /puppyone skill install/);
}
assert.match(commandReference, /\[puppyone:skill\] end of guide v<version>/);
for (const code of ["APP_NOT_INSTALLED", "APP_UPDATE_REQUIRED", "CLI_UPDATE_REQUIRED", "UNSUPPORTED_TYPE", "FILE_TOO_LARGE", "COMMAND_REMOVED"]) {
  assert.ok(commandReference.includes(code), `command reference is missing ${code}`);
}

for (const option of ["--intro", "--no-intro"]) {
  assert.match(rootHelp(), new RegExp(option));
  assert.match(readme, new RegExp(option));
  assert.match(commandReference, new RegExp(option));
}

for (const group of [
  "auth",
  "org",
  "project",
  "template",
  "config",
  "ap",
  "fs",
  "status",
]) {
  assert.match(rootHelp(), new RegExp(`^  ${group}(?:[ |\\[])`, "m"));
  assert.ok(readme.includes(`\`${group}\``), `README is missing ${group}`);
  assert.ok(
    commandReference.includes(group),
    `command reference is missing ${group}`,
  );
}

const apProfileCommands = new Set([
  "login",
  "use",
  "list",
  "current",
  "logout",
  "clear",
]);
const documentedCommandPaths = [];

function collectCommandPaths(command, prefix = []) {
  for (const child of command.commands) {
    const parts = [...prefix, child.name()];
    const isDuplicatedApFilesystemCommand = (
      parts[0] === "ap"
      && parts.length === 2
      && !apProfileCommands.has(parts[1])
    );

    if (!isDuplicatedApFilesystemCommand) {
      documentedCommandPaths.push(parts.join(" "));
    }
    collectCommandPaths(child, parts);
  }
}

collectCommandPaths(createCloudProgram());

const removedCommands = ["access", "import", "synchronize", "gateway", "chat"];
for (const removed of removedCommands) {
  assert.ok(
    !createCloudProgram().commands.some((command) => command.name() === removed),
    `${removed} must not be registered`,
  );
  assert.doesNotMatch(rootHelp(), new RegExp(`^  ${removed}\\b`, "m"));
}
for (const documentation of [readme, commandReference, read("docs/getting-started.md")]) {
  assert.doesNotMatch(documentation, /puppyone (?:cloud )?(?:desktop|access|import|synchronize|gateway|chat)\b/);
}

for (const commandPath of documentedCommandPaths) {
  assert.ok(
    commandReference.includes(commandPath),
    `command reference is missing: ${commandPath}`,
  );
}

for (const relativePath of markdownFiles) {
  const absolutePath = path.join(repositoryRoot, relativePath);
  const markdown = fs.readFileSync(absolutePath, "utf8");
  const fenceCount = markdown.match(/^```/gm)?.length ?? 0;
  assert.equal(
    fenceCount % 2,
    0,
    `${relativePath} has an unclosed fenced code block`,
  );

  for (const match of markdown.matchAll(/\[[^\]]*]\(([^)]+)\)/g)) {
    const target = match[1].trim();
    if (/^(?:https?:|mailto:|#)/.test(target)) continue;

    const filename = decodeURIComponent(target.split("#")[0]);
    if (!filename) continue;

    const resolved = path.resolve(path.dirname(absolutePath), filename);
    assert.ok(
      fs.existsSync(resolved),
      `${relativePath} has a broken local link: ${target}`,
    );
  }
}

console.log("documentation tests passed");
