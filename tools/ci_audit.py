"""Report a single frozen nightly run; this output can never authorize publication."""
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import subprocess


GATES = ('fast-gate', 'macos', 'cross-platform', 'server', 'mobile', 'diagnostics', 'receipt', 'build')


def summarize(needs, jobs, now, url):
    source = needs.get('fast-gate', {}).get('outputs', {})
    sha, tree = (source.get(field, '') for field in ('snapshot', 'tree'))
    outcomes = {gate: needs.get(gate, {}).get('result', 'missing') for gate in GATES}
    complete = all(re.fullmatch('[0-9a-f]{40}', value) for value in (sha, tree))
    success = complete and all(value == 'success' for value in outcomes.values())
    if jobs is None:
        state = 'INCOMPLETE'
    else:
        state = 'PASS' if success else 'BLOCKED'
    attempts = []
    for job in jobs or []:
        if not job.get('completed_at'):
            continue
        seconds = None
        if job.get('started_at'):
            seconds = int((datetime.fromisoformat(job['completed_at']) -
                           datetime.fromisoformat(job['started_at'])).total_seconds())
        attempts.append(dict(job=job['name'], id=job['id'], attempt=job['run_attempt'], seconds=seconds,
                             outcome=job['conclusion'], started=job['started_at'], ended=job['completed_at'],
                             failedSteps=[s['name'] for s in job['steps'] if s['conclusion'] == 'failure']))
    return dict(status=state, ref='refs/heads/qubits', commit=sha, tree=tree, url=url, asOf=now,
                gates=outcomes, jobs=attempts, plan=json.loads(source.get('plan') or '{}'),
                authorizesRelease=False)


def markdown(report):
    lines = [f"## qubits nightly · {report['status']}", '',
             f"{report['asOf']} · [run & logs]({report['url']})", '',
             f"Commit `{report['commit'] or 'missing'}` · tree `{report['tree'] or 'missing'}`", '',
             'Audit only. No release credit. Protected staging is verified separately.', '',
             '| Required gate | Status |', '|---|---|']
    lines += [f'| {gate} | {result} |' for gate, result in report['gates'].items()]
    lines += ['', 'Completed jobs across attempts, including quarantine. Parallel times are not additive.',
              '', '| Attempt | Job | Result | Seconds | Failed steps |', '|---|---|---|---:|---|']
    for job in report['jobs']:
        lines.append(f"| {job['attempt']} | [{job['job']}]({report['url']}/job/{job['id']}) | "
                     f"{job['outcome']} | {job['seconds']} | {', '.join(job['failedSteps'])} |")
    return '\n'.join(lines) + '\n'


def main():
    repo, run = os.environ['GITHUB_REPOSITORY'], os.environ['GITHUB_RUN_ID']
    url = f"{os.environ['GITHUB_SERVER_URL']}/{repo}/actions/runs/{run}"
    try:
        pages = subprocess.check_output(['gh', 'api', '--paginate', '--slurp',
            f'repos/{repo}/actions/runs/{run}/jobs?filter=all&per_page=100'], timeout=90)
        jobs = [job for page in json.loads(pages) for job in page['jobs']] or None
    except (OSError, subprocess.SubprocessError, ValueError, KeyError):
        jobs = None
    report = summarize(json.loads(os.environ['JOB_RESULTS']), jobs, datetime.now(timezone.utc).isoformat(), url)
    output = Path('artifacts/audit')
    output.mkdir(parents=True, exist_ok=True)
    (output / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
    text = markdown(report)
    (output / 'report.md').write_text(text, encoding='utf-8')
    with open(os.environ['GITHUB_STEP_SUMMARY'], 'a', encoding='utf-8') as stream:
        stream.write(text)
    if report['status'] != 'PASS':
        raise SystemExit('Nightly verification failed or audit information is incomplete')


if __name__ == '__main__':
    main()
