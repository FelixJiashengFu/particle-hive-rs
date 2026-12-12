from importlib.util import find_spec
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import numpy as np

from qm_ts import calculate, command

FIX = Path(__file__).resolve().parents[1] / "tests/fixtures"


def options(*flags):
    return command().parse_args([str(FIX / "qm-nh3-guess.xyz"), "--basis", "sto-3g", *flags])


class SaddleTests(unittest.TestCase):
    def test_invalid_controls(self):
        for flag in ("--ds", "--max-steps", "--irc-steps", "--force-tol"):
            with self.assertRaises(ValueError):
                calculate(options(flag, "-1"))

    @unittest.skipUnless(find_spec("pyscf") and find_spec("geometric"), "needs PySCF + geomeTRIC")
    def test_inversion(self):
        with TemporaryDirectory() as d:
            path = Path(d) / "saddle.xyz"
            r = calculate(options("--irc-steps", "60", "--out", str(path)))
            self.assertTrue(r["both_minima"])
            self.assertAlmostEqual(r["wavenumbers_cm_inverse"][0], -1081.27, delta=0.5)
            heights = []
            for branch in r["irc"]:
                energies = [r["total_energy_eh"]] + [p["energy_eh"] for p in branch["points"]]
                self.assertTrue(np.all(np.diff(energies) < 0))
                self.assertTrue(np.all(np.array(branch["endpoint_cm_inverse"]) > 0))
                self.assertAlmostEqual(energies[0] - energies[-1], 0.01775445, places=6)
                xyz = np.array(branch["points"][-1]["xyz_angstrom"])
                heights.append(xyz[0, 2] - xyz[1:, 2].mean())
            self.assertLess(heights[0] * heights[1], -0.16)
            opts = options("--verify-only", "--irc-steps", "1")
            opts.input = path
            short = calculate(opts)
            self.assertFalse(short["both_minima"])
            self.assertEqual(short["irc"][0]["status"], "step_limit")

    @unittest.skipUnless(find_spec("pyscf"), "needs PySCF")
    def test_reject_minimum(self):
        with TemporaryDirectory() as d:
            opts = options("--verify-only")
            opts.input = Path(d) / "h2.xyz"
            opts.input.write_text("2\nH2\nH 0 0 0\nH 0 0 0.712229854\n")
            with self.assertRaisesRegex(ValueError, "imaginary"):
                calculate(opts)


if __name__ == "__main__":
    unittest.main()
