# First-order saddles and IRC / 过渡态与内禀反应坐标

Install numpy, pyscf and geometric. Run from the root with a **near-saddle guess**
in angstrom or a [selected fragment](MOLECULAR-QM.md). Example with PySCF 2.15.1
and geomeTRIC 1.1.1:

    python tools/qm_ts.py tests/fixtures/qm-nh3-guess.xyz --basis sto-3g --out saddle.xyz --irc-steps 60 > inversion.json
    python tools/qm_ts.py saddle.xyz --basis sto-3g --verify-only --ds 0.02 --irc-steps 120 > finer.json

The first command uses a Cartesian [geomeTRIC transition search](https://geometric.readthedocs.io/en/latest/transition.html)
with an initial analytic Hessian. Both commands rebuild the closed-shell reference
and require max atomic force <= 5e-5 Eh/bohr and exactly one imaginary projected
vibration of magnitude >= 20 cm^-1. Inspect the eigenvector to identify the reaction.
Mode signs are arbitrary. Without --irc-steps only the saddle is reported.

Each branch starts one signed step along that mode. Explicit midpoint integration
then follows normalized downhill gradients in mass-weighted Cartesian space.
Steps are halved for a reversed midpoint tangent or uphill energy.
The signed coordinate sums accepted chord lengths in angstrom sqrt(u).
Only an endpoint below the force threshold with all positive projected vibrations
is marked minimum. Inspect both structures. Two minima alone do not establish
that the intended basins are connected. Stalls and exhausted budgets return partial paths.
Reduce ds and tighten force tolerance to check discretization. Stiff systems, very
soft modes, state crossings and changes in SCF solution need independent checks.

氨反转示例在 RHF/STO-3G 下得到约 1081i cm⁻¹ 的伞式振动，两侧氮原子位于
氢原子平面的相反侧。两端与鞍点的电子能差各约 0.01775445 Eh。
这是小基组回归算例，未含零点能、热修正或隧穿效应，不能直接当作实验势垒。
请检查 both_minima、末端结构和虚频方向，缩小步长复核路径。
