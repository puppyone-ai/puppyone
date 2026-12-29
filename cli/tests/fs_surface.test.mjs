import assert from "node:assert/strict";

import { createCloudProgram } from "../src/cloud/program.js";

// ── Executable form of the documented fs fidelity table ────────────
//
// The scoped filesystem surface is contracted in two places:
//
//   - server fields:  puppyone-cloud backend/src/version_engine/scoped_fs/
//                     registry.py (FS_TOOL_SPECS)
//   - documentation:  puppy-issues document/puppyone-cli/cloud/
//                     fs-semantics.md (section 3) and commands.md
//
// Flags are a CLI-surface concern: several are composed or rendered
// client-side and have no server field, which is why they must be
// pinned here rather than derived from the registry. Adding or removing
// a flag without updating the documented table is a contract defect, so
// this snapshot fails until both move together.
//
// Regenerate after an intentional change:
//
//   node -e "import('./src/cloud/program.js').then(({createCloudProgram})=>{ \
//     const fs = createCloudProgram().commands.find(c=>c.name()==='fs'); \
//     const o={}; for (const c of fs.commands) o[c.name()]=c.options \
//       .map(x=>x.long||x.short).sort(); \
//     console.log(JSON.stringify(o,null,2)); })"

const EXPECTED_FS_FLAGS = {
  "ls": [
    "--all",
    "--almost-all",
    "--classify",
    "--directory",
    "--human-readable",
    "--limit",
    "--long",
    "--one-column",
    "--recursive",
    "--reverse",
    "--slash-directories",
    "--sort",
    "--sort-size",
    "--sort-time"
  ],
  "tree": [
    "--all",
    "--depth",
    "--directories-only",
    "--level",
    "--limit"
  ],
  "find": [
    "--limit"
  ],
  "grep": [
    "--after-context",
    "--all",
    "--basic-regexp",
    "--before-context",
    "--binary-files",
    "--binary-files-without-match",
    "--byte-offset",
    "--color",
    "--colour",
    "--context",
    "--count",
    "--dereference-recursive",
    "--devices",
    "--directories",
    "--exclude",
    "--exclude-dir",
    "--expression",
    "--extended-regexp",
    "--file",
    "--files-with-matches",
    "--files-without-match",
    "--fixed-strings",
    "--hidden",
    "--ignore-case",
    "--include",
    "--invert-match",
    "--label",
    "--limit",
    "--line-buffered",
    "--line-number",
    "--line-regexp",
    "--max-bytes",
    "--max-count",
    "--max-depth",
    "--max-files",
    "--no-filename",
    "--no-line-number",
    "--no-messages",
    "--only-matching",
    "--perl-regexp",
    "--quiet",
    "--recursive",
    "--regexp",
    "--silent",
    "--text",
    "--with-filename",
    "--word-regexp"
  ],
  "cat": [],
  "head": [
    "--bytes",
    "--lines"
  ],
  "tail": [
    "--bytes",
    "--lines"
  ],
  "stat": [],
  "write": [
    "--base-commit",
    "--content",
    "--file",
    "--message",
    "--type"
  ],
  "mkdir": [
    "--parents"
  ],
  "touch": [],
  "upload": [
    "--force",
    "--ignore-file",
    "--include-blocklist",
    "--include-gitignored",
    "--include-hidden",
    "--limit",
    "--max-depth",
    "--message",
    "--no-clobber",
    "--no-default-ignores",
    "--recursive",
    "--yes"
  ],
  "download": [
    "--force",
    "--limit",
    "--max-depth",
    "--no-clobber",
    "--recursive"
  ],
  "cp": [
    "--force",
    "--interactive",
    "--message",
    "--no-clobber",
    "--no-target-directory",
    "--recursive",
    "--target-directory",
    "-R"
  ],
  "mv": [
    "--force",
    "--interactive",
    "--message",
    "--no-clobber",
    "--no-target-directory",
    "--target-directory"
  ],
  "rmdir": [
    "--parents"
  ],
  "rm": [
    "--force",
    "--recursive",
    "-R"
  ],
  "semantics": []
};

const program = createCloudProgram();
const fsCommand = program.commands.find((command) => command.name() === "fs");
assert.ok(fsCommand, "the cloud program must register an `fs` command");

// ── The documented command set is exactly the registered set ───────
{
  const registered = fsCommand.commands.map((command) => command.name());
  assert.deepEqual(
    [...registered].sort(),
    Object.keys(EXPECTED_FS_FLAGS).sort(),
    "fs subcommand set drifted from the documented table",
  );
  assert.equal(registered.length, 18, "fs-semantics.md section 3 lists 18 commands");
}

// ── Each command exposes exactly the documented flags ──────────────
{
  for (const [name, expected] of Object.entries(EXPECTED_FS_FLAGS)) {
    const command = fsCommand.commands.find((candidate) => candidate.name() === name);
    assert.ok(command, `missing fs subcommand: ${name}`);
    const actual = command.options.map((option) => option.long || option.short).sort();
    assert.deepEqual(
      actual,
      expected,
      `fs ${name} flag surface drifted\n  expected: ${expected.join(" ")}\n  actual:   ${actual.join(" ")}`,
    );
  }
}

// ── Profile overrides apply to the whole fs group ──────────────────
// Documented in commands.md; these live on `fs` itself, not per command.
{
  const groupFlags = fsCommand.options.map((option) => option.long).sort();
  assert.deepEqual(groupFlags, ["--access-key", "--actor", "--api-url", "--profile"]);
}

// ── POSIX short-flag spellings that must never silently change ─────
// Agents emit GNU-style short flags; a renamed short option breaks them
// without any type error. Pinned per fs-semantics.md section 3.
{
  const shortFlags = {
    ls: { "-l": "--long", "-a": "--all", "-R": "--recursive", "-1": "--one-column" },
    tree: { "-L": "--level", "-d": "--directories-only", "-a": "--all" },
    grep: {
      "-i": "--ignore-case",
      "-v": "--invert-match",
      "-n": "--line-number",
      "-c": "--count",
      "-l": "--files-with-matches",
      "-m": "--max-count",
      "-A": "--after-context",
      "-B": "--before-context",
      "-C": "--context",
      "-E": "--extended-regexp",
      "-F": "--fixed-strings",
      "-w": "--word-regexp",
      "-o": "--only-matching",
    },
    head: { "-n": "--lines", "-c": "--bytes" },
    tail: { "-n": "--lines", "-c": "--bytes" },
    cp: { "-r": "--recursive", "-f": "--force", "-i": "--interactive", "-n": "--no-clobber" },
    mv: { "-f": "--force", "-i": "--interactive", "-n": "--no-clobber" },
    rm: { "-r": "--recursive", "-f": "--force" },
    mkdir: { "-p": "--parents" },
    rmdir: { "-p": "--parents" },
    write: { "-m": "--message" },
  };

  for (const [name, pairs] of Object.entries(shortFlags)) {
    const command = fsCommand.commands.find((candidate) => candidate.name() === name);
    assert.ok(command, `missing fs subcommand: ${name}`);
    for (const [short, long] of Object.entries(pairs)) {
      const option = command.options.find((candidate) => candidate.short === short);
      assert.ok(option, `fs ${name} lost the ${short} short flag`);
      assert.equal(
        option.long,
        long,
        `fs ${name} ${short} now maps to ${option.long}, not ${long}`,
      );
    }
  }
}

// ── `-P` must exist and be documented as an explicit failure ───────
// fs-semantics.md section 3: a flag that would change match semantics is
// rejected outright rather than silently remapped.
{
  const grep = fsCommand.commands.find((command) => command.name() === "grep");
  const perl = grep.options.find((option) => option.short === "-P");
  assert.ok(perl, "grep must still accept -P in order to reject it explicitly");
  assert.match(perl.description, /unsupported/i);
}

console.log("fs command surface: ok");
