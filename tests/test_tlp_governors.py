"""Exercise the OpenRC governor selector against synthetic CPUFreq policies."""
from pathlib import Path
import subprocess
import tempfile
import unittest

HOOK = Path(__file__).resolve().parents[1] / "settings/data/uflinux-tlp.confd"


class GovernorTests(unittest.TestCase):
    def select(self, *policies):
        with tempfile.TemporaryDirectory() as root:
            for index, (driver, governors) in enumerate(policies):
                policy = Path(root) / f"policy{index}"
                policy.mkdir()
                (policy / "scaling_driver").write_text(driver + "\n")
                (policy / "scaling_available_governors").write_text(governors + " \n")
            output = subprocess.check_output(
                ["sh", "-ec", '. "$1"; uflinux_governors "$2"', "sh", HOOK, root],
                text=True,
            )
            return dict(line.removeprefix("CPU_SCALING_GOVERNOR_ON_").split("=")
                        for line in output.splitlines())

    def test_t430(self):
        self.assertEqual(self.select(("intel_cpufreq", "ondemand performance schedutil")),
                         dict(PRF="performance", BAL="ondemand", SAV="schedutil"))

    def test_active(self):
        for driver in ("intel_pstate", "amd-pstate-epp"):
            self.assertEqual(self.select((driver, "performance powersave")),
                             dict(PRF="performance", BAL="powersave", SAV="powersave"))

    def test_intersection(self):
        self.assertEqual(self.select(("amd-pstate", "performance schedutil ondemand"),
                                     ("amd-pstate", "schedutil performance")),
                         dict(PRF="performance", BAL="schedutil", SAV="schedutil"))
        self.assertEqual(self.select(("acpi-cpufreq", "ondemand")),
                         dict(BAL="ondemand", SAV="ondemand"))

    def test_leave_kernel_in_control(self):
        self.assertEqual(self.select(), {})
        self.assertEqual(self.select(("unknown", "performance schedutil")), {})
        self.assertEqual(self.select(("intel_cpufreq", "performance powersave")), {})
        self.assertEqual(self.select(("intel_cpufreq", "performance ondemand"),
                                     ("intel_cpufreq", "performance schedutil")), {})
