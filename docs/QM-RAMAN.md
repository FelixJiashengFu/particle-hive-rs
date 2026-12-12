# Harmonic Raman spectra / 谐振拉曼光谱

Use NumPy, SciPy and PySCF in the repository root.

    python tools/qm_raman.py tests/fixtures/qm-water-rhf-min.xyz --basis sto-3g --laser-nm 532 --temperature 298.15 --csv water.csv > sticks.json
    python tools/qm_raman.py tests/fixtures/qm-water-rhf-min.xyz --basis sto-3g --mass 1=2.0141 --mass 2=2.0141 --field 0.0005 --dq 0.001 > heavy.json

The IR and Raman commands share the same stationary singlet check, projected
Hessian and isotope masses. For each mode Q, displace by ±dq in angstrom sqrt(u).
At each displaced geometry solve six SCFs with ±field along each Cartesian
axis. The derivative of dipole with respect to field gives the static polarizability
volume after multiplication by bohr³ in angstrom³. Symmetrize and difference
along Q to obtain tensor D. Check field and displacement convergence separately.

With a = trace(D)/3 and g² = 1.5 times the squared Frobenius norm of D − aI,
activity is 45a² + 7g² in Å⁴/u. Polarized depolarization is 3g²/(45a² + 4g²)
and undefined for dark lines. Stokes weights multiply activity by the fourth
power of the positive scattered wavenumber divided by the mode wavenumber
and by 1 − exp(−hcν/kT). Nonpositive scattered wavenumbers receive zero weight.
The optional Gaussian CSV and JSON sticks each use their own maximum of one
unless all intensities vanish. Laser wavelength changes the scattering weight
only. These are static, off-resonance Placzek estimates without absolute calibration.

For a check, compute RHF CPHF polarizabilities with pyscf-properties at the same
six displaced water structures and difference by mode. The resulting activities
9.26522, 47.81184 and 21.55108 Å⁴/u are regression references for the test.
The optional comparison package is unnecessary at runtime.

先在相同理论水平优化分子，再计算拉曼活性、退偏比和相对斯托克斯光谱。
每个振动模式需要额外 12 次自洽场计算。--mass 可更换同位素质量。
水分子示例采用极小基组，仅用于回归测试。实际研究请检查基组、有限场强、
位移步长与频率误差。此方法不包含共振增强或非谐性。
