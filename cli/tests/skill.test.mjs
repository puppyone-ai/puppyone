import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { renderGuide, runSkill, SKILL_NAME, skillHelp } from "../src/app/skill.js";
import { readNativeGuide } from "../src/app/native.js";
import { version } from "../src/version.js";

const repositoryRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const skillRoot = path.join(repositoryRoot, "skills", SKILL_NAME);
const read = (relativePath) => readFileSync(path.join(repositoryRoot, relativePath), "utf8");

function capture() {
  let output = "";
  return { write(value) { output += value; }, get output() { return output; } };
}

async function skill(argv, options = {}) {
  const stdout = capture();
  const stderr = capture();
  const code = await runSkill(argv, { stdout, stderr, ...options });
  return { code, stdout: stdout.output, stderr: stderr.output };
}

// ── The entry Skill ──────────────────────────────────────────

{
  const entry = read(`skills/${SKILL_NAME}/SKILL.md`);
  const frontmatter = entry.match(/^---\n([\s\S]*?)\n---\n/)?.[1];
  assert.ok(frontmatter, "SKILL.md starts with frontmatter");
  assert.match(frontmatter, new RegExp(`^name: ${SKILL_NAME}$`, "m"), "the name matches the directory");
  const description = frontmatter.match(/^description: (.+)$/m)?.[1] ?? "";
  assert.ok(description.length > 0 && description.length <= 1024, "the description fits the Agent Skills limit");
  assert.match(description, /read this Skill by default/);
  assert.match(description, /another computer or device/);
  assert.match(description, /my Mac at home/);
  assert.match(description, /authorization requirements/);
  assert.match(frontmatter, /^  version: "1\.3\.0"$/m, "entry and CLI have independent lifecycles");
  assert.match(frontmatter, /^  bootstrap: true$/m);
  // Agent discovery and the live CLI guide must agree on the phone route.
  const native = read("native/guide.md");
  for (const text of [entry, native]) {
    for (const term of ["puppyone ls --json", "Computer Use", "Cua Driver CLI", "`cua-driver`", "iPhone Mirroring", "Android", "authorized ADB"]) {
      assert.ok(text.includes(term), "missing phone routing information: " + term);
    }
    assert.match(text, /owning\s+computer/i);
    assert.match(text, /never start MCP/i);
    assert.doesNotMatch(text, /cua-driver mcp|execute[^\n]*cua-driver|puppyone @?\S+ device /);
  }
  assert.doesNotMatch(entry, /cua-driver (call|describe)/, "driver examples ship in the CLI guide only");
  assert.ok(native.includes("run cua-driver -- call list_windows '{}'"));
  assert.ok(native.includes("run cua-driver -- describe get_window_state"));
  assert.match(native, /cannot open a remote Computer Use session/);
  assert.match(native, /attachment ID is not an ADB serial/);
  assert.match(entry, /```bash\npuppyone skill\n```/);
  assert.match(entry, /\[puppyone:skill\] end of guide/);

  for (const match of entry.matchAll(/\]\(([^)]+)\)/g)) {
    assert.ok(existsSync(path.join(skillRoot, match[1])), `SKILL.md links to a missing file: ${match[1]}`);
  }
  const interfaceFile = read(`skills/${SKILL_NAME}/agents/openai.yaml`);
  for (const match of interfaceFile.matchAll(/icon_\w+: "\.\/([^"]+)"/g)) {
    assert.ok(existsSync(path.join(skillRoot, match[1])), `openai.yaml names a missing icon: ${match[1]}`);
  }
  assert.match(interfaceFile, new RegExp(`\\$${SKILL_NAME}`));

  const install = read(`skills/${SKILL_NAME}/references/install.md`);
  assert.match(install, /npm install --global puppyone@latest/);
  assert.match(install, /https:\/\/www\.puppyone\.ai\/download/);
  assert.match(install, /Never download, install, or update PuppyOne yourself/);
  assert.doesNotMatch(install, /xattr|curl |\.dmg/, "the Skill never installs the app");

  // The Rust client embeds the npm entry. Never maintain another template.
  const nativeSource = read("native/skill.rs");
  assert.ok(nativeSource.includes('include_str!("../skills/puppyone/SKILL.md")'));
  assert.ok(nativeSource.includes('include_str!("../skills/puppyone/references/setup.md")'));

  const manifest = JSON.parse(read("package.json"));
  assert.ok(manifest.files.includes("skills/"), "the npm package ships the Skill");
}

// ── puppyone skill ───────────────────────────────────────────

{
  const guide = await renderGuide(version, null);
  const lines = guide.trimEnd().split("\n");
  assert.equal(lines[0], `[puppyone:skill] ${SKILL_NAME} usage guide v${version}`);
  assert.equal(lines.at(-1), `[puppyone:skill] end of guide v${version}`);
  for (const rule of [
    "There is no setup step: run `puppyone open` directly.",
    "run `puppyone check`",
    "puppyone open --background",
    "puppyone open --json",
    "When unsure, use `--background`.",
    "do not open the\n  same file again after each edit",
  ]) assert.ok(guide.includes(rule), `the guide says: ${rule}`);
  for (const exitCode of ["0", "1", "2", "3", "4"]) {
    assert.match(guide, new RegExp(`^\\| \`${exitCode}\` \\|`, "m"), `the guide explains exit code ${exitCode}`);
  }

  for (const missing of [null, { legacy: true }]) {
    const fallback = await renderGuide(version, missing);
    assert.match(fallback, /no verified phone directory/);
    assert.match(fallback, /Stop here for phone requests.*cua-driver.*owning computer.*never MCP.*iPhone Mirroring.*Android.*ADB/);
    assert.doesNotMatch(fallback, /cua-driver (call|describe|mcp)/);
  }
  const combined = await renderGuide(version, { version, body: read("native/guide.md") });
  assert.ok(combined.includes(read("native/guide.md")));
  assert.ok(!combined.includes("no verified phone directory"));

  const printed = await skill([], { nativeGuide: () => null });
  assert.equal(printed.code, 0);
  assert.equal(printed.stdout, guide, "puppyone skill prints the guide unchanged");

  const help = await skill(["--help"]);
  assert.equal(help.stdout, skillHelp());

  const unknown = await skill(["foo"]);
  assert.equal(unknown.code, 2);
  assert.match(unknown.stderr, /^Error: Unknown argument: foo\nHint: Run `puppyone skill --help`\.\n$/);
}

// ── puppyone skill install ───────────────────────────────────

async function withHome(run) {
  const home = await mkdtemp(path.join("/tmp", "po-skill-"));
  try {
    await run(home);
  } finally {
    await rm(home, { recursive: true, force: true });
  }
}

await withHome(async (home) => {
  // Without ~/.claude only the shared Agents directory is used.
  const first = await skill(["install"], { homeDirectory: home });
  assert.equal(first.code, 0);
  assert.equal(first.stdout, `Installed ${SKILL_NAME} in ~/.agents/skills/${SKILL_NAME}\n`);
  const installed = path.join(home, ".agents", "skills", SKILL_NAME);
  assert.equal(await readFile(path.join(installed, "SKILL.md"), "utf8"), read(`skills/${SKILL_NAME}/SKILL.md`));
  assert.ok(existsSync(path.join(installed, "references", "install.md")));
  assert.ok(existsSync(path.join(installed, "assets", "icon.png")));
  assert.equal(JSON.parse(await readFile(path.join(installed, ".puppyone-cli.json"), "utf8")).version, version);
  assert.equal(existsSync(path.join(home, ".claude", "skills")), false);

  await mkdir(path.join(home, ".claude"));
  const second = await skill(["install", "--json"], { homeDirectory: home });
  assert.deepEqual(JSON.parse(second.stdout), {
    success: true,
    skill: SKILL_NAME,
    version,
    targets: [
      { path: installed, status: "unchanged" },
      { path: path.join(home, ".claude", "skills", SKILL_NAME), status: "installed" },
    ],
  });
});

await withHome(async (home) => {
  // A Skill of the same name that someone else put there is never overwritten by default.
  const userCopy = path.join(home, ".agents", "skills", SKILL_NAME);
  await mkdir(userCopy, { recursive: true });
  await writeFile(path.join(userCopy, "SKILL.md"), "mine\n");
  const elsewhere = path.join(home, "linked-skill");
  await mkdir(elsewhere);
  await writeFile(path.join(elsewhere, "SKILL.md"), "linked\n");
  await mkdir(path.join(home, ".claude", "skills"), { recursive: true });
  await symlink(elsewhere, path.join(home, ".claude", "skills", SKILL_NAME));

  const skipped = await skill(["install"], { homeDirectory: home });
  assert.equal(skipped.code, 0);
  assert.match(skipped.stdout, /^Left ~\/\.agents\/skills\/puppyone alone: it is user-managed or modified\. Use --force to replace it\.\n/);
  assert.equal(await readFile(path.join(userCopy, "SKILL.md"), "utf8"), "mine\n");

  const forced = await skill(["install", "--force", "--json"], { homeDirectory: home });
  assert.deepEqual(JSON.parse(forced.stdout).targets.map((target) => target.status), ["replaced", "replaced"]);
  assert.equal(await readFile(path.join(userCopy, "SKILL.md"), "utf8"), read(`skills/${SKILL_NAME}/SKILL.md`));
  assert.equal(await readFile(path.join(elsewhere, "SKILL.md"), "utf8"), "linked\n", "replacing a link leaves what it pointed to");
});

await withHome(async (home) => {
  const project = path.join(home, "project", ".claude", "skills");
  const result = await skill(["install", "--dir", project], { homeDirectory: home });
  assert.equal(result.code, 0);
  assert.ok(existsSync(path.join(project, SKILL_NAME, "SKILL.md")));
  assert.equal(existsSync(path.join(home, ".agents")), false, "--dir replaces the default directories");

  assert.equal((await skill(["install", "--dir"], { homeDirectory: home })).code, 2);
  assert.equal((await skill(["install", "--bogus"], { homeDirectory: home })).code, 2);
});

await withHome(async (home) => {
  const dir = path.join(home, ".agents", "skills", SKILL_NAME);
  await skill(["install"], { homeDirectory: home });
  await writeFile(path.join(dir, "SKILL.md"), "user edit");
  const result = await skill(["install", "--json"], { homeDirectory: home });
  assert.equal(JSON.parse(result.stdout).targets[0].status, "skipped");
  assert.equal(await readFile(path.join(dir, "SKILL.md"), "utf8"), "user edit");
});

{
  const candidates = [fileURLToPath(import.meta.url)];
  const native = (stdout) => readNativeGuide({ candidates, run: (binary, args, opts) => {
    assert.equal(binary, candidates[0]);
    assert.deepEqual(args, ["skill"]);
    assert.equal(opts.shell, false);
    return { status: 0, stdout };
  }});
  const start = "[puppyone:skill] usage guide v1.2.3\n# Remote tasks\n";
  const end = "[puppyone:skill] end of guide v1.2.3\n";
  const result = await skill([], { nativeGuide: () => native(start + end) });
  assert.equal(result.code, 0);
  assert.match(result.stdout, /Native CLI v1.2.3/);
  assert.match(result.stdout, /# Remote tasks/);
  assert.match(result.stdout, /puppyone open/);
  assert.equal(result.stdout.match(/\[puppyone:skill\]/g).length, 2);
  assert.equal(readNativeGuide({ candidates: [] }), null);
  assert.deepEqual(readNativeGuide({ candidates, run: () => ({ status: 2 }) }), { legacy: true });
  for (const bad of [start, end, start + end + end, start + end.replace("1.2.3", "2.3.4")]) {
    assert.throws(() => native(bad), /Incomplete/);
  }
}

console.log("skill tests passed");
