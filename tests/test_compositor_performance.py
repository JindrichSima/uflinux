import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('compositor_performance',
    Path(__file__).resolve().parents[1] / 'scripts/compositor-performance.py')
probe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(probe)


class PerformanceTests(unittest.TestCase):
    def test_presentation_intervals(self):
        rows = ['0 10000000 1', 'discarded', '10000000 10000000 1', '30000000 10000000 1']
        metrics = probe.summarize(rows, 100)
        self.assertAlmostEqual(metrics['missed_percent'], 100 / 3)
        self.assertEqual(metrics['discarded'], 1)
        self.assertEqual(metrics['p99_periods'], 2)
        for invalid in [rows + ['40000000 0 0'], rows[::-1], rows[:1]]:
            with self.assertRaises(ValueError):
                probe.summarize(invalid, 100)

    def test_compare_requires_matched_runs_and_checks_limits(self):
        rows = [dict(variant=name, setup=['device', 60], idle_cpu=.1, idle_pss_kib=10000,
                     settled_pss_kib=12000, p99_periods=1, missed_percent=0)
                for name in ('labwc', 'pila', 'optimized') for _ in range(3)]
        self.assertFalse(probe.compare(rows)['failures'])
        for row in rows[-2:]:
            row.update(p99_periods=1.3, missed_percent=.5, idle_cpu=.4, settled_pss_kib=20000)
        self.assertEqual(set(probe.compare(rows)['failures']),
                         {'p99_periods', 'missed_percent', 'idle_cpu', 'settled_pss_kib'})
        with self.assertRaises(ValueError):
            probe.compare(rows[:-1])
        rows[-1]['setup'] = ['device', 120]
        with self.assertRaises(ValueError):
            probe.compare(rows)
