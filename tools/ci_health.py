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


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('repos', nargs='+')
    parser.add_argument('--limit', type=int, default=100, choices=range(1, 1001), metavar='1..1000')
    args = parser.parse_args()
    print('# CI health\n')
    print('Times in minutes and seconds include queue time for first-attempt successes only. '
          'Failure rate uses final failures and successes. Skips are workflow-level. '
          'See individual test reports for skipped cases.')
    for repo in args.repos:
        report(repo, args.limit)
