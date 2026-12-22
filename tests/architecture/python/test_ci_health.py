import unittest

from ci_health import release_metrics, summarize


class HealthTests(unittest.TestCase):
    def test_retries_do_not_count_human_delay_as_compute(self):
        ok = dict(name='Build', event='push', run_attempt=1, status='completed',
                  created_at='2026-12-15T10:00:00Z', updated_at='2026-12-15T10:01:23Z',
                  conclusion='success')
        rows = [ok, dict(ok, run_attempt=3, updated_at='2026-12-15T13:00:00Z'),
                dict(ok, conclusion='cancelled'), dict(ok, conclusion='skipped'),
                dict(ok, conclusion='failure'), dict(ok, status='in_progress')]
        self.assertEqual(list(summarize(rows)), [
            ('Build', 'push', 5, '33%', 1, 1, 2, 1, '1:23', '1:23')])

    def test_no_timed_runs_is_not_zero_seconds(self):
        row = dict(name='Build', event='schedule', run_attempt=1, status='completed',
                   conclusion='skipped')
        self.assertEqual(list(summarize([row]))[0][-3:], (0, '—', '—'))

    def test_release_counts_actual_attempts_without_summing_parallel_time(self):
        start = '2026-12-21T13:00:00Z'
        finish = '2026-12-21T14:00:00Z'
        job = dict(name='win-app / compile', created_at=start, started_at='2026-12-21T13:02:00Z',
                   completed_at='2026-12-21T13:10:00Z', conclusion='failure',
                   steps=[dict(name='Compile one stamped component', started_at=start, conclusion='failure')])
        push = dict(id=1, path='.github/workflows/rust-tests.yml', head_branch='qubits', event='push',
                    status='completed', conclusion='success', run_attempt=2, created_at=start,
                    updated_at=finish, jobs=[])
        stable = dict(push, id=2, path='.github/workflows/desktop-stable-release.yml', event='workflow_dispatch',
                      jobs=[job, dict(job, conclusion='skipped'), dict(job, name='mac-app / compile', steps=[])])
        result = release_metrics([push, push, stable])
        self.assertEqual(result['Elapsed seconds'], 3600)
        self.assertEqual(result['Seconds to first failed job'], 600)
        self.assertEqual(result['Acceptance attempts'], 2)
        self.assertEqual(result['Longest job start latency (s)'], 120)
        self.assertEqual(result['win-app component compiles started'], 1)
        self.assertEqual(result['mac-app component compiles started'], 0)
        for runs in ([push], [stable], [push, dict(stable, conclusion='failure')]):
            with self.assertRaises(ValueError):
                release_metrics(runs)
