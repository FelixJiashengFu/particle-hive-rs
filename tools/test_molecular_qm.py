from importlib.util import find_spec
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import numpy as np

from molecular_qm import calculate, geometry, parser


class MoleculeTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "test.xyz"

    def args(self, *flags):
        return parser().parse_args([str(self.path), "--basis", "sto-3g", *flags])

    def test_boundary_fragment(self):
        self.path.write_text('2\nLattice="10 0 0 0 10 0 0 0 1" pbc="T T F" '
                             'Properties=species:S:1:pos:R:3:id:I:1 Step=1 Time=1\n'
                             'A 0.2 0 0 20\nA 9.8 0 0 7\n')
        flags = ["--step", "1", "--ids", "7", "20", "--angstrom-per-unit", "2"]
        ids, symbols, xyz = geometry(self.args(*flags, "--element", "A=H"))
        self.assertEqual((ids, symbols), ([7, 20], ["H", "H"]))
        np.testing.assert_allclose(xyz[1], [0.8, 0, 0])
        with self.assertRaisesRegex(ValueError, "map"):
            geometry(self.args(*flags))
        with self.assertRaisesRegex(ValueError, "step"):
            geometry(self.args())

    @unittest.skipUnless(find_spec("pyscf"), "install PySCF for electronic structure")
    def test_rhf_reference_and_energy_derivative(self):
        def point(z):
            self.path.write_text(f"2\nH2\nH 0 0 0\nH 0 0 {z}\n")
            return calculate(self.args())
        result = point(0.74)
        self.assertAlmostEqual(result["total_energy_eh"], -1.1167593074, places=8)
        h = 1e-4
        slope = (point(0.74+h)["total_energy_eh"] - point(0.74-h)["total_energy_eh"]) / (2*h)
        self.assertAlmostEqual(result["atoms"][1]["force_eh_per_bohr"][2],
                               -0.5291772109 * slope, places=7)
        with self.assertRaisesRegex(ValueError, "stationary"):
            calculate(self.args("--modes"))

    @unittest.skipUnless(find_spec("pyscf"), "install PySCF for normal modes")
    def test_diatomic_stretch(self):
        self.path.write_text("2\nH2\nH 0 0 0\nH 0 0 0.712229854\n")
        mode, = calculate(self.args("--modes"))["modes"]
        self.assertAlmostEqual(mode["wavenumber_cm_inverse"], 5480.77, delta=1.0)

    @unittest.skipUnless(find_spec("pyscf"), "install PySCF for electronic structure")
    def test_spin_and_pbe(self):
        self.path.write_text("1\nHydrogen\nH 0 0 0\n")
        with self.assertRaisesRegex(ValueError, "multiplicity"):
            calculate(self.args())
        result = calculate(self.args("--multiplicity", "2", "--method", "pbe"))
        self.assertAlmostEqual(result["spin_squared"], 0.75)
        self.assertIsNone(result["frontier"]["beta"]["homo_eh"])

    @unittest.skipUnless(find_spec("pyscf"), "install PySCF for electronic structure")
    def test_gallery_fragment_pbe(self):
        self.path = (Path(__file__).resolve().parents[1] /
                     "docs/phase-gallery/frames/ionic-film.xyz.gz")
        result = calculate(self.args("--step", "50000", "--ids", "0", "227",
                                     "--element", "Cl=Cl", "--element", "Na=Na",
                                     "--angstrom-per-unit", "1", "--method", "pbe"))
        self.assertEqual(result["electrons"], 28)
        self.assertAlmostEqual(sum(a["mulliken_charge_e"] for a in result["atoms"]), 0)
        net = np.sum([a["force_eh_per_bohr"] for a in result["atoms"]], axis=0)
        np.testing.assert_allclose(net, 0, atol=1e-6)


if __name__ == "__main__":
    unittest.main()
