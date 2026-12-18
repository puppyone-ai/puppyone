"""Bind Stable to its exact main receipt and the Internal build tested on qubits."""
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

import ci_sections as sections
from ci_reuse import git, latest_push
from source_identity import verify_source_receipt


def internal_commit(receipt, sha, run_id, repository):
    sections.validate_candidate(receipt, run_id)
    sections.require(receipt.get('baseCommit') == sha and receipt.get('repository') == repository,
                     'wrong main receipt origin')
    tree = git('rev-parse', f'{sha}^{{tree}}')
    sections.require(receipt.get('sourceTree') == tree, 'wrong main release tree')
    source = receipt.get('promotedFrom', sha)
    sections.require(re.fullmatch('[0-9a-f]{40}', source), 'invalid Internal source')
    if source != sha:
        parents = git('show', '-s', '--format=%P', sha).split()
        sections.require(len(parents) == 2 and parents[1] == source and
                         git('merge-base', *parents) == parents[0] and
                         git('rev-parse', f'{source}^{{tree}}') == tree,
                         'Internal commit is not the unchanged qubits parent')
    sections.require(receipt.get('sectionCommits') == dict.fromkeys(sections.SECTIONS, source),
                     'mixed candidate commits')
    return source


def main():
    ctx = sections.context()
    sha, repo = ctx['baseCommit'], ctx['repository']
    version = json.loads((sections.ROOT / 'package.json').read_text())['version']
    sections.require(os.environ['GITHUB_REF'] == 'refs/tags/v' + version and
                     re.fullmatch(r'\d+\.\d+\.\d+', version) and
                     git('rev-parse', f'refs/tags/v{version}^{{commit}}') == sha and
                     git('merge-base', 'refs/remotes/origin/main', sha) == sha,
                     'Stable must be a tagged main commit')
    sections.require(re.fullmatch(r'v' + re.escape(version) + r'-internal\.[1-9]\d*',
                                  os.environ['INTERNAL_TAG']), 'invalid Internal version or tag')
    run = latest_push(ctx, 'main')
    sections.require(run and run.isdigit(), 'missing successful main push')
    with tempfile.TemporaryDirectory() as folder:
        subprocess.run(['gh', 'run', 'download', run, '-R', repo, '-n', 'rust-macos-acceptance',
                        '-D', folder], timeout=180, check=True)
        receipt = json.loads((Path(folder) / 'gpui-verification/result.json').read_text())
    verify_source_receipt(receipt)
    sections.validate_matrix(receipt.get('platformMatrix'))
    source = internal_commit(receipt, sha, run, repo)
    if source != sha:
        prior = latest_push(dict(ctx, baseCommit=source), 'qubits')
        sections.require(prior and receipt['sectionRuns'] == dict.fromkeys(sections.SECTIONS, prior),
                         'candidate push superseded, failed or unavailable')
    print(f'Stable {sha}: main verification {run}, tested Internal source {source}')
    with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as output:
        print(f'promotion_commit={source}', f'ci_run_id={run}', sep='\n', file=output)


if __name__ == '__main__':
    main()
