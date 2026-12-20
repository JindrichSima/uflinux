import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/memory-workload.py"
spec = importlib.util.spec_from_file_location("workload", SCRIPT)
workload = importlib.util.module_from_spec(spec)
spec.loader.exec_module(workload)


class WorkloadTests(unittest.TestCase):
    def test_descendants_missing_counters_and_optional_telemetry(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "1/task/5").mkdir(parents=True)
            (root / "1/task/5/children").write_text("2 3")
            (root / "2").mkdir()
            (root / "1/status").write_text("VmRSS: 111 kB\nVmHWM: 222 kB\n")
            (root / "2/status").write_text("VmRSS: 333 kB\n")
            (root / "meminfo").write_text("MemTotal: 512 kB\nMemAvailable: 300 kB\n"
                                         "Buffers: 4 kB\nCached: 80 kB\nSReclaimable: 7 kB\n")
            (root / "2/smaps_rollup").write_text("Pss: 44 kB\nPss_Anon: 11 kB\nPss_File: 33 kB\nLazyFree: 3 kB\n")
            (root / "memory.events").write_text("oom 1\n")
            (root / "memory.peak").write_text("345")
            (root / "memory.stat").write_text("anon 10\nfile 20\nfile_mapped 12\npgfault 30\n")
            with patch.object(workload, "PROC", root), patch.object(workload, "SYS", root):
                record = workload.sample([1, 2], root, root)
            self.assertEqual(record["mem_kib"]["Used"], 212)
            self.assertEqual(record["mem_kib"]["BuffCache"], 91)
            self.assertNotIn("memory_psi", record)
            self.assertEqual(record["cgroup_events"], {"oom": 1})
            self.assertEqual(record["cgroup_bytes"], {"memory.peak": 345, "anon": 10, "file": 20, "file_mapped": 12})
            self.assertIn("inodes", record["filesystem"])
            self.assertEqual(record["process_kib"], {
                "1": {"VmRSS": 111, "VmHWM": 222},
                "2": {"VmRSS": 333, "Pss": 44, "Pss_Anon": 11, "Pss_File": 33, "LazyFree": 3},
            })

    def test_exit_status_and_no_command_arguments_in_log(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "samples"
            done = subprocess.run([sys.executable, str(SCRIPT), "--label", "test",
                                   "--output", str(path), "--", sys.executable,
                                   "-c", "raise SystemExit(7)", "private"])
            self.assertEqual(done.returncode, 7)
            self.assertNotIn("private", path.read_text())
            rows = [json.loads(line) for line in path.read_text().splitlines()]
            self.assertEqual(rows[-1]["exit_code"], 7)
            self.assertIn("mem_kib", rows[0])
