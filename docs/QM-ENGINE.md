# CPU and CUDA molecular forces / 分子能量与原子力

Run in the repository root with NumPy and PySCF. See [input selection](MOLECULAR-QM.md).
For NVIDIA install a consistent [GPU4PySCF stack](https://pyscf.org/user/gpu.html).
For example, with supported CUDA 12 hardware and drivers in a fresh environment:

    python -m pip install pyscf cupy-cuda12x gpu4pyscf-cuda12x cutensor-cu12
    python tools/qm_engine.py tests/fixtures/qm-water.xyz --method pbe --density-fit
    CUDA_VISIBLE_DEVICES=0 python tools/qm_engine.py tests/fixtures/qm-water.xyz --method pbe --density-fit --device cuda --check-cpu
    HIVE_TEST_CUDA=1 python -m unittest discover -s tools -p test_qm_engine.py

The optional density fit changes the integral approximation on both devices.
Each call builds a new isolated reference, converts it with to_gpu when requested,
requires SCF convergence and returns forces in Eh/bohr, including DFT grid response.
CPU parity checks use 1e-6 Eh for energy and 1e-5 Eh/bohr per force component.
A failed check, unsupported combination or unavailable GPU stops the run.
Compare like settings and inspect the electronic state, especially for open shells.
Timings include reference construction and evaluation after backend setup, including
synchronization on CUDA. First calls can include kernel compilation. Repeat on
representative molecules before drawing performance conclusions.

默认使用 CPU。加上 --device cuda 可启用 GPU4PySCF，缺少设备时会报错。
--check-cpu 用相同方法和密度拟合设置复算，检查能量和每个力分量。
结果记录设备与版本。小分子的单次计时不能代表加速比。
