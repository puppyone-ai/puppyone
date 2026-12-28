# Development and Release Flow

Adopted on 2026-12-10. All development and CI/CD in this repository follows this document. Where another document describes branches differently, this one wins.

**In one sentence: `qubits` is for testing, `main` is for releasing. Big changes are finished on their own branch before they enter `qubits`, and `main` only takes `qubits`.**

How this document is organised:

- Sections 1–5: branches. What each one is for, which way they merge, and where releases come from.
- Section 6: how each kind of branch is merged.
- Section 7: CI/CD.
- Sections 8–9: how community contributors take part, and what is not in place yet.

"The owner" below means the repository owner, who approves releases.

The [Web architecture](web/ARCHITECTURE.md) describes the shared Rust rules, browser runtime and standalone deployment boundary.

## 1. What each branch is for

| Branch | Purpose | Branch from | Merges into | Lifetime | Rules |
|---|---|---|---|---|---|
| `main` | The stable release users get. Version tags go only here | — | — | Permanent | Only accepts merges from `qubits`, approved by the owner |
| `qubits` | Testing and integration. Any commit can become an internal test build (connected to staging) | — | `main` | Permanent | Holds only finished work, so it can be released at any time |
| `refactor/<name>` | One big change: a large refactor, or a feature that takes more than 1–2 days | `qubits` | `qubits`, once, when finished | Until finished | One branch per big change. `qubits` is merged into it daily. Merging it into `qubits` needs the owner's approval and happens right after a release |
| `try/<name>` | An experiment we may not keep | `qubits` | Never | Any | Must not be merged into `qubits`. If we decide to do it, start a `refactor/` or `feat/` branch |
| `fix/<description>` | Bug fixes, including urgent ones | `qubits` | `qubits` | 1–2 days | Merge once checks pass and it has been reviewed |
| `feat/<description>` | Small features | `qubits` | `qubits` | 1–2 days | If it takes longer than 1–2 days, use `refactor/` |
| `chore/<description>` | Docs, CI, dependencies, cleanup | `qubits` | `qubits` | 1–2 days | Same as `fix/` |
| `claude/…`, `codex/…`, `agy/…` and similar | Short branches named by AI tools | `qubits` | `qubits` | 1–2 days | Treated as `fix/` or `feat/`. **Big changes and experiments must not use these prefixes**: use `refactor/` or `try/` |
| `revert-…` | Created by GitHub's Revert button | `qubits` | `qubits` | Same day | Treated as `fix/` |
| `dependabot/…`, `bot/…` | Created by bots | `qubits` | `qubits` | Managed by the bot | People do not push to them |

**No longer created:**

- `hotfix/`, `release/`, `temp/`, `newmu`;
- `feature/` and `bugfix/`: use `feat/` and `fix/`;
- `perf/`, `docs/`, `ci/`: use `fix/` or `chore/`.

**Branch names:**

- Lowercase words joined by hyphens. No spaces, underscores, capitals or double hyphens (`--`).
- Keep the description short and include the issue number if there is one. For example `fix/482-save-drops-text`, `refactor/markdown-engine`, `try/voice-input`.
- AI branches start the description with what they do, for example `claude/fix-save-drops-text`.

These rules are based on [Conventional Branch 1.1.0](https://conventionalbranch.org/), trimmed to fit our flow.

## 2. Two directions: don't mix them up

```
qubits          ---fix A----o----fix B----o----fix C----o-------------o-------->
                            | [1]         | [1]         | [1]         ^ [2]
                            v             v             v             |
refactor/xxx    o-----------o-------------o-------------o-------------+
```

- **[1]** Daily: **merge `qubits` into the refactor branch.** As fixes A, B and C land on `qubits`, the refactor branch picks them up, so the final merge back has few conflicts.
- **[2]** Once: when the refactor is finished, **merge the refactor branch into `qubits`**. Then delete the refactor branch.

Until the refactor is finished, `qubits` contains none of its code, so `qubits` can be released at any time.

## 3. Where releases come from

```
                                   v0.7.0                      v0.7.1
main            ======================o===========================o============>
                                      ^ [2] review                ^ [2] review
                                      |                           |
qubits          ------fix A-----o-----o-----fix B-------o---------o---fix C---->
                                | [1]                   | [1]
                                v                       v
                         internal build          internal build
```

- **[1]** Any commit on `qubits` can become an internal test build (for example `0.6.0-internal.75`). It is for the team only, connects to staging, and is not an official version.
- **[2]** After the owner approves, `qubits` is merged into `main` and the stable release ships from `main`. **Version tags (such as v0.7.0) go only on `main`.** The stable release is the same code as the internal build that was tested.

## 4. A full week

Time runs left to right. Each horizontal line is a branch.

```
                       Mon          Tue         Wed         Thu         Fri      next Mon

                            ship 0.7              ship 0.7.1                ship 0.8
main                  ========o=====================o=========================o==========>
(what users get)              ^ [1]                 ^ [3]                     ^ [5]
                              | review              | review                  | review
qubits                --fix A-o---o---------o-fix B-o---o----fix C-o----------o---------->
(always releasable)               | [2]     |           |          ^ [4] refactor lands
                                  v         v           v          |
refactor/markdown     o-ongoing---o---------o-----------o----------+ [6] delete
(one per refactor)
```

- **[1]** Monday: fix A lands on `qubits`. After the owner approves, `qubits` is merged into `main` and the stable release ships.
- **[2]** Daily: `qubits` is merged into the refactor branch.
- **[3]** Wednesday: fix B is urgent. It lands on `qubits`, the owner approves, and it reaches `main` the same day. Urgent fixes take the same path; there are no hotfix branches.
- **[4]** Thursday, right after a release: the refactor, already tested on its own branch, is merged into `qubits` in one go.
- **[5]** Friday: after the owner approves, `qubits` is merged into `main` and the stable release ships. This release includes the refactor.
- **[6]** The refactor branch is deleted once it has been merged.

Fixes A, B and C are each a short `fix/` branch, merged into `qubits` within a day or two. Their own lines are not drawn.

## 5. Rules

1. **`main` only takes `qubits`.** There are no hotfix branches; urgent fixes also go `qubits` → `main`.
2. **`qubits` holds only finished work.** Half-done big changes stay out, so `qubits` can always be released as it is.
3. **Small changes** (bug fixes, small features, urgent fixes): open a short `fix/`, `feat/` or `chore/` branch from `qubits` and merge it back within a day or two.
4. **Big changes:**
   - Open one `refactor/<name>` per big change. Don't share a branch between big changes: when one is finished and another isn't, the whole branch is stuck again.
   - Merge `qubits` into the refactor branch daily (not the other way round), so the final merge doesn't drown in conflicts.
   - Before merging into `qubits`, run the full checks and test a build on the refactor branch itself.
   - Merge into `qubits` in one go, right after a release. If `qubits` breaks afterwards, revert that merge as a whole so it doesn't block the next release.
5. **Review:** the owner reviews only two things: `qubits` → `main`, and `refactor/*` → `qubits`. Everything else relies on CI and AI review.
6. **After a release:** `main` and `qubits` should be the same code. If the merge left a merge commit on `main`, merge `main` back into `qubits`.
7. **Experiments** live on `try/<name>` and are never merged into `qubits`.
8. **Branch names** follow the table in section 1. Prefixes are not just labels: bots and gates recognise branches by their prefix.

One risk remains. Between [4] (the refactor lands on `qubits`) and [5] (the next release), an urgent fix can only reach `main` together with the refactor. That is why big changes are merged right after a release, and tested before they are merged.

## 6. How each kind of branch is merged

The table lists every allowed merge direction. **Anything not in the table is not allowed**, for example `fix/` straight into `main`, or `try/` into `qubits`.

| From → to | Who merges, and how | Before merging | Merge method | Afterwards |
|---|---|---|---|---|
| `fix/`, `feat/`, `chore/`, AI branches, `revert-…` → `qubits` | Open a PR. Team members may also merge several finished short branches into `qubits` locally, run the local checks, and push once, so CI runs once | The PR checks in section 7 are green, and AI review has looked at it | Squash: one PR becomes one commit, so one revert undoes it. Local team merges use a normal merge | Delete the branch |
| A community fork's branch → `qubits` | Open a PR; a maintainer reviews and merges it | Same as above. For a first-time contributor, a maintainer reviews the code first, then clicks "Approve and run workflows" so CI runs | Same as above | — |
| `dependabot/…`, `bot/…` → `qubits` | The bot opens a PR; a maintainer merges it | Checks are green | Same as above | Delete the branch |
| `qubits` → `refactor/<name>` | A bot merges daily. Until the bot exists, the refactor's lead merges by hand | No conflicts. On a conflict, the bot opens a PR for the refactor's lead to resolve | Merge commit. **Never rebase**: several people use a refactor branch, and a rebase rewrites commits they already have | — |
| `refactor/<name>` → `qubits` | Open a PR; it is merged **after the owner approves** | Full checks have run on the refactor branch (including the ones PRs normally skip) and a build has been tested. Merge right after a release | Merge commit, so `git revert -m 1 <merge commit>` undoes it in one step | Delete the refactor branch. If `qubits` breaks, revert the whole merge |
| `qubits` → `main` | A release PR. **Only the owner** can approve it | Checks are green on this `qubits` commit, and an internal build of this commit has been installed and used | Merge commit. **Never squash or rebase**: otherwise the commits on `main` no longer match `qubits`, and the next merge conflicts | Ship the stable release from `main` (see section 7). Then merge `main` back into `qubits` |
| `main` → `qubits` | After a release, a bot merges. Until the bot exists, the owner merges by hand | — | Merge commit, or fast-forward | Both branches are the same code again |
| `try/<name>` → anything | **Never merged** | — | — | If we decide to do it, start a new `refactor/` or `feat/` from `qubits` and move over what is needed |

Four hard rules:

1. **Nobody pushes directly to `main`**, and nobody force-pushes `main` or `qubits`.
2. **Pushed commits are never rewritten.** Others may already be using them, so no rebase and no force push. Local commits you haven't pushed yet can be rebased freely.
3. **One PR, one purpose.** Keep unrelated changes in separate PRs, so each one can be reverted on its own.
4. **If checks go red after a merge into `qubits`, whoever merged owns it.** If your change caused it, fix it right away, or revert. If it is a known flaky test, say so in the PR and rerun.

## 7. CI/CD: from a commit to the user

- **CI** is the checks that run automatically on every change.
- **CD** is building, signing and shipping to users automatically.

Desktop CD delivers verified installers. Windows unsigned builds require manual updates.

```
======================================================================================
①  Write code on a branch from qubits: fix/ feat/ chore/ (big changes: refactor/)
======================================================================================
      │ open a PR into qubits
      ▼
======================================================================================
②  The fast gate selects the changed platforms and crates.
    Build requires all selected jobs to pass.
======================================================================================
      │ all green: merge into qubits
      ▼
======================================================================================
③  qubits runs the affected products’ regression suites on the merged commit
======================================================================================
      │ freeze [full-ci]: a maintainer may start Desktop Internal Release in parallel
      ▼
======================================================================================
④  Internal test build: macOS + Windows + Linux, on GitHub Releases, connected to staging,
    for the team only
======================================================================================
      │ installed and used without problems: the owner approves qubits → main
      ▼
======================================================================================
⑤  Stable release: the owner runs "Desktop Stable Release" with that internal
    build's tag, then approves signing
======================================================================================
      │ sign, notarize, upload to the update feed
      ▼
======================================================================================
⑥  Verify public download and update endpoints. Continue six-hour feed monitoring.
======================================================================================
```

### What each workflow does

Workflow files live in `.github/workflows/`.

| Workflow | When it runs | What it does |
|---|---|---|
| `rust-tests.yml` | PRs, pushes to integration and release branches, nightly and manual runs | Always emit Build. Run affected PR tests, validate macOS regression sections on pushes, and assemble release evidence for desktop candidates. |
| `rust-cross-platform.yml` | Selected by the planner or triggered manually | Windows and Linux checks. Windows installation runs for candidates and installer changes. Linux packaging runs nightly, on package changes, on request or with the `ci:packages` PR label. |
| `mobile-tests.yml` | Selected PRs, integration pushes, nightly or manual runs | Route iOS, Android and shared mobile Rust checks. On frozen pushes the desktop Build owns the affected Rust bridge checks. Native app tests run separately. |
| `rust-editor-gates.yml` | Nightly or manual diagnostics | Measure frame costs and run long Markdown fuzzing. |
| `desktop-internal-build.yml` (Desktop Internal Release) | Manual dispatch once the exact push is visible | Compile in parallel. Verify all three installations and protected staging before attestation and publication. |
| `desktop-stable-release.yml` (Desktop Stable Release) | Run by hand by the owner | Promote the approved Internal build, sign and notarize macOS, package Windows and Linux, and publish one verified release set. Signing runs in the `desktop-signing` environment and needs the owner's approval |
| `desktop-linux-build.yml` | Called automatically by Internal and Stable | Build the x64 GPUI desktop once, test the packaged .deb and AppImage on Ubuntu, and hand off the verified bundle and Creative SDK without deployment credentials. |
| `desktop-update-feed-monitor.yml` | Every 6 hours | Checks that the update feed is correct, so users can get the latest stable release |

### Run a release candidate

Include `[full-ci]` in the frozen commit pushed to `qubits`. Manual `full=true` rehearses the checks but cannot replace that push. The 01:30 China-time audit pins one `qubits` SHA, including on retries, and writes `qubits-audit-<attempt>` even on test failures. The audit is not release evidence. Protected staging uses its own authorization.

Run full desktop acceptance once on GitHub for the frozen `qubits` push. The planner compares the
whole tree against `main`. Schema 2 records macOS native, workspace and release checks, both Host
targets, Windows and Linux regression, and lightweight NSIS verification. Linux packages and the
shared Rust bridge follow their inputs. Native phone builds run separately. Reserve long editor fuzzing
and timing measurements for diagnostics. Only a direct `rust-cross-platform.yml` dispatch with
`signed_product_pair=true` builds two full test-signed products. A newer frozen push supersedes older
first-attempt acceptance. Retry failed jobs within the same run while the artifacts are available.

Dispatch Internal on the same ref once the push is visible. The default rehearsal cannot be promoted.
For publication enable `publish_release`. Check staging credentials and the Screen relay before compiling.
Read-only jobs build app and SDK per platform. Windows and Linux package and install during acceptance. GitHub
queues the macOS handoff behind acceptance and the job verifies the pinned push and receipt. All three
installations and live checks must pass before attestation. Successful distribution of all three bundles
records the Internal tag and acceptance run number for Stable.

Linux needs no extra dispatch or release switch. Both installers and `<channel>-linux.yml`
must match the same version and source. The first Linux publication requires both the Linux
catalog and latest pointer to be absent. Later runs must advance the published version.
The Stable website manifest lists the AppImage under `linux-x64` and the Debian package under
`linux-x64-deb`. Both use immutable download URLs.

Stable compiles its own components from the approved main tag. Authenticode builds retain protected
in-job compilation because the expected publisher is a build input. Signing and distribution remain
protected operations. See [TESTING.md](TESTING.md) for Windows upgrade requirements.

The same-repository `qubits` → `main` release PR and the merge push may reuse this result. Verify the
actual Git parents, candidate ancestry, unchanged Git tree, exact base, source hashes, latest trusted
push, complete check inventory and nonempty workspace shards. A fork, changed merge result, new base,
missing or expired proof forces full checks on the release PR and main; `ci:packages` requests fresh checks.
The PR never issues release evidence. The main join records its own SHA and the original section commits
and run IDs. Stable checks the exact main receipt, then verifies the approved Internal tag against the
attested candidate commit. A fresh main acceptance without that mapping needs its own Internal build.
No signature, notarization, feed, archive, installed-app or owner-approval check is replaced by reuse.

Only a successful join writes `rust-macos-acceptance`. It compares every section against the fresh source checkout, checks the complete test inventory and verifies every workspace shard and exact native test. Regular CI, release CI and local `python3 tools/verify.py` skip coverage measurement and thresholds. See [TESTING.md](TESTING.md) for the optional report.

### Run the checks locally first

```bash
cargo run                                        # build and open PuppyOne
python3 tools/verify.py --layer architecture     # architecture, layout and tooling
cargo test --locked --workspace -- unit_tests::  # unit tests; also component_tests:: and integration_tests::
python3 tools/verify.py                          # local suite; CI splits acceptance into sections
python3 tools/preflight.py                       # for maintainers before a release: runs every release step that needs no secrets
```

See [`TESTING.md`](TESTING.md) for the test layers and what each one may use.

### Who can release

Signing certificates and release keys live only in GitHub protected environments (such as `desktop-signing`). Code in a PR cannot reach them. So:

- anyone can contribute code;
- only maintainers can build internal releases and ship stable releases;
- signing a stable release also needs the owner's approval.

## 8. How community contributors take part

This repository is public. External contributors follow these steps.

1. **Open an issue first for big changes.** Small bug fixes can go straight to a PR.
2. **Fork the repository and branch from `qubits`.** Name the branch as in section 1:
   ```bash
   git remote add upstream https://github.com/puppyone-ai/puppyone.git
   git fetch upstream
   git checkout -b fix/482-save-drops-text upstream/qubits
   ```
3. **Run the checks locally first.** The commands are in section 7. At least run the fast gate and the unit tests.
4. **Open the PR into `qubits`, not `main`.** Describe what changed and how you tested it. Write commit subjects like `fix(editor): …` or `feat(chat): …` ([Conventional Commits](https://www.conventionalcommits.org/)).
5. **First contribution:** CI does not run automatically. A maintainer reviews the code, then clicks "Approve and run workflows".
6. **If checks are red:** first check whether your change caused it. If it is a known flaky test, say so in the PR; a maintainer confirms and reruns it.
7. **Merging:** a maintainer reviews the PR and merges it into `qubits`. It ships with the next `qubits` → `main`.
8. **Big community changes:** once agreed in the issue, a maintainer opens a `refactor/<name>` branch in this repository. Your PRs merge into that branch, and the finished branch merges into `qubits` in one go.

## 9. Not in place yet

**Branch protection**

- `qubits` has no protection; the team can push to it directly.
- `main` only requires the `Build` check. It requires no PR and no review, and does not restrict where changes come from.
- Target: `main` accepts only PRs from `qubits`, approved by the owner. The cloud repository's `main-release-gate.yml` can be reused.
- The repository settings allow squash and rebase merges. A ruleset should limit `main` to merge commits.

**CI is not trustworthy yet**

- Pushes to `qubits` since 2026-11-28: `rust-tests.yml` was green 11 times out of 30, and `rust-cross-platform.yml` once out of 30.
- Flaky tests have to be quarantined first. Otherwise contributors can't tell whether they broke something, or it was red already.

**Bots**

None exist yet. These are done by hand:

- merging `qubits` into refactor branches daily;
- merging `main` back into `qubits` after a release;
- checking branch names. Nothing stops a branch name outside the table in section 1 today, or a PR from `try/*`.

**Releases**

- The stable release workflow does not yet check that the internal build's commit has been merged into `main`.
