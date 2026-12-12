# Born–Oppenheimer dynamics / 从头算分子动力学

Install numpy and pyscf. Example from the repository root:

    python tools/qm_aimd.py tests/fixtures/qm-h2-stretched.xyz --basis sto-3g --steps 40 --dt-fs 0.1 --temperature 0 --max-drift 0.00002 --out h2.xyz > h2.json
    python tools/qm_aimd.py tests/fixtures/qm-water.xyz --method pbe --density-fit --steps 20 --temperature 300 --seed 77 --out water.xyz > water.json

The [molecular input rules](MOLECULAR-QM.md) apply. The selected fragment is
isolated. Launch velocities are seeded Gaussian draws with center-of-mass
translation removed and kinetic energy rescaled to the initial temperature.
The 3N−3 degrees of freedom retain rotation. Zero kelvin starts at rest.
There is no thermostat. Starting away from a minimum can heat the molecule.

Velocity Verlet runs in atomic units using PySCF isotope-average masses, with
a fresh converged electronic solution and analytic forces at every geometry.
Use --device cuda with the [optional GPU engine](QM-ENGINE.md) after checking
CPU parity on representative structures. Check the SCF state along the path.
This is classical nuclear motion on a single HF or KS surface. Bond breaking,
state changes and nonadiabatic dynamics need extra care or different methods.

The top-level molecular metadata describe the initial geometry. JSON records
total energy drift from step zero in Eh, temperature and total momentum.
The nonperiodic Extended XYZ has steps 0 through N, angstrom positions, stable
IDs, vel_angstrom_fs, forces in eV/angstrom, potential energy in eV and time_fs.
Read with ase.io.read("h2.xyz", index=":"). The destination must be new on
a filesystem supporting hard links. Failed SCF or --max-drift aborts before
publishing the trajectory. Keep the JSON together with the trajectory.

用拉伸的氢分子在 RHF/STO-3G 下从静止开始运行 4 fs，步长 0.2、0.1、0.05 fs
对应的最大总能量偏差约为 6.59e-5、1.65e-5、4.13e-6 Eh。
这是短时间的积分精度检查。正式采样前，应按体系复核时间步长、电子态与长时能量漂移。
初始温度仅决定初速度，整个过程按 NVE 演化。
