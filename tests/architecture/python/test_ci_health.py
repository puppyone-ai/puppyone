import unittest

from ci_health import summarize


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
