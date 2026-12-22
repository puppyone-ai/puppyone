#!/usr/bin/env python3
"""Read-only GitHub Actions report. Use one or more owner/repo arguments."""
import argparse
from collections import defaultdict
from datetime import datetime
import json
import math
import re
import subprocess


def summarize(rows):
    groups = defaultdict(list)
    for row in rows:
        if row['status'] != 'completed':
            continue
        groups[(row['name'], row['event'])].append(row)
    for key, runs in sorted(groups.items()):
        attempts = [r['run_attempt'] for r in runs]
        # updated_at of a retry includes operator delay. Exclude those runs
        # from the latency sample and count their extra attempts separately.
        durations = sorted(
            (datetime.fromisoformat(r['updated_at']) - datetime.fromisoformat(r['created_at'])).total_seconds()
            for r in runs if r['run_attempt'] == 1 and r['conclusion'] == 'success'
        )
        def percentile(p):
            if not durations:
                return '—'
            seconds = int(durations[math.ceil(p * len(durations)) - 1])
            return f'{seconds // 60}:{seconds % 60:02d}'

        final = [r['conclusion'] for r in runs]
        failures = sum(v in ('failure', 'timed_out', 'action_required', 'startup_failure') for v in final)
        denominator = failures + final.count('success')
        yield (*key, len(runs), f'{failures / denominator:.0%}' if denominator else '—',
               final.count('cancelled'), final.count('skipped'), sum(a - 1 for a in attempts),
               len(durations), percentile(.5), percentile(.95))


def report(repo, limit):
    if not re.fullmatch(r'[\w.-]+/[\w.-]+', repo):
        raise ValueError('Use owner/repo')
    rows = []
    for page in range(1, math.ceil(limit / 100) + 1):
        data = json.loads(subprocess.check_output(
            ['gh', 'api', f'repos/{repo}/actions/runs?per_page=100&page={page}']
        ))['workflow_runs']
        rows.extend(data)
        if len(data) < 100:
            break
    runs = {r['id']: r for r in rows[:limit]}
    print(f'\n## {repo} ({len(runs)} recent workflow runs)\n')
    print('|Workflow|Event|Completed|Failure rate|Cancelled|Skipped|Extra attempts|Timed|P50|P95|')
    print('|---|---|---:|---:|---:|---:|---:|---:|---:|---:|')
    for row in summarize(runs.values()):
        print('|', ' | '.join(str(x).replace('|', r'\|') for x in row), '|')


def release_metrics(runs):
    """Measure one explicit cohort. Overlapping runs never add to elapsed time."""
    runs = {run['id']: run for run in runs}.values()
    pushes = [run for run in runs if run['path'].endswith('/rust-tests.yml')
              and run['head_branch'] == 'qubits' and run['event'] == 'push']
    stable = [run for run in runs if run['path'].endswith('/desktop-stable-release.yml')
              and run['status'] == 'completed' and run['conclusion'] == 'success']
    if not pushes or len(stable) != 1:
        raise ValueError('Select frozen qubits pushes and exactly one successful Stable run')
    when = datetime.fromisoformat
    start = min(when(run['created_at']) for run in pushes)
    end = when(stable[0]['updated_at'])
    if any(when(run['created_at']) < start or when(run['updated_at']) > end for run in runs):
        raise ValueError('Run outside the selected release window')
    jobs = [job for run in runs for job in run['jobs'] if job['conclusion'] != 'skipped']
    failures = [when(j['completed_at']) for j in jobs if j['completed_at']
                and j['conclusion'] in ('failure', 'timed_out', 'startup_failure')]
    # Job creation can include prerequisite and approval time. This is
    # start latency, not an estimate of billed runner or queue minutes.
    waits = [(when(j['started_at']) - when(j['created_at'])).total_seconds()
             for j in jobs if j.get('started_at') and j.get('created_at')]
    compiles = {target: 0 for target in ('win-app', 'win-sdk', 'mac-app', 'mac-sdk')}
    for job in jobs:
        key = job['name'].split(' / ')[0]
        if key in compiles and any(step['name'] == 'Compile one stamped component'
                                   and step.get('started_at') and step['conclusion'] != 'skipped'
                                   for step in job['steps']):
            compiles[key] += 1
    return {'Elapsed seconds': int((end - start).total_seconds()),
            'Seconds to first failed job': int((min(failures) - start).total_seconds()) if failures else None,
            'Frozen pushes': len(pushes), 'Acceptance attempts': sum(r['run_attempt'] for r in pushes),
            'Longest job start latency (s)': int(max(waits)) if waits else None,
            'Full Windows fixture jobs started': sum(bool(j.get('started_at')) and
                j['name'].endswith('Build the signed Windows upgrade fixtures') for j in jobs),
            **{f'{target} component compiles started': count for target, count in compiles.items()}}


def release_report(repo, ids):
    if not re.fullmatch(r'[\w.-]+/[\w.-]+', repo):
        raise ValueError('Use owner/repo')
    runs = []
    for number in dict.fromkeys(ids):
        url = f'repos/{repo}/actions/runs/{number}'
        run = json.loads(subprocess.check_output(['gh', 'api', url]))
        pages = json.loads(subprocess.check_output(['gh', 'api', '--paginate', '--slurp',
                                                    url + '/jobs?filter=all&per_page=100']))
        run['jobs'] = [job for page in pages for job in page['jobs']]
        runs.append(run)
    print(json.dumps(release_metrics(runs), indent=2))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('repos', nargs='+')
    parser.add_argument('--limit', type=int, default=100, choices=range(1, 1001), metavar='1..1000')
    parser.add_argument('--release-runs', nargs='+', type=int, metavar='RUN_ID',
                        help='Frozen pushes, related release runs and one successful Stable, including retries')
    args = parser.parse_args()
    if args.release_runs:
        if len(args.repos) != 1:
            parser.error('A release report requires exactly one repository')
        release_report(args.repos[0], args.release_runs)
        raise SystemExit(0)
    print('# CI health\n')
    print('Times in minutes and seconds include queue time for first-attempt successes only. '
          'Failure rate uses final failures and successes. Skips are workflow-level. '
          'See individual test reports for skipped cases.')
    for repo in args.repos:
        report(repo, args.limit)
