# 直接静态结构因子 · Direct static structure factor

比较周期盒里不同方向或尺度上的密度起伏。原有的 `structure_factor` 对有限范围的径向分布函数加窗积分。新命令直接使用粒子坐标，能保留方向信息。两种算法对有限体系可能给出不同结果。

Use the native CLI to resolve density fluctuations by orientation or length scale. This estimator works directly from positions. Its finite-cell results can differ from the existing windowed RDF transform.

```sh
particle-hive-rs trajectory structure-factor docs/phase-gallery/frames/ionic-film.xyz.gz \
  --k-max 2 --bins 80 > film.csv
particle-hive-rs trajectory structure-factor docs/phase-gallery/frames/silicon-cycle.xyz.gz \
  --species Si --start-step 4000 --k-max 3 --per-mode > silicon.csv
```

## 归一化 · Normalization

$$
\mathbf{k}=2\pi(h/L_x,k/L_y,l/L_z),\qquad
S(\mathbf{k})=\frac{1}{FN}\sum_{t=1}^{F}
\left|\sum_{j=1}^{N}\exp(i\mathbf{k}\cdot\mathbf{r}_{jt})\right|^2 .
$$

- 只接受固定正交周期盒的 HIVE Extended XYZ（可 gzip），需要 `pos`、`id`、`species`。二维膜取 $l=0$。步数窗口两端均含，所选 $F$ 帧等权，即使末尾采样间隔较短也如此。先取模平方再平均。
- $N$ 为所选粒子数。`--species Si` 限定求和与分母中的 $N$。各粒子权重均为 1，结果为无量纲数密度结构因子。全体系结果含各物种间的交叉贡献，但不单独分解。未引入实验散射因子或强度标定。
- 波数为弧度每模型长度，对应尺度 $2\pi/|\mathbf{k}|$。默认截止值为最长周期边上基频的 6 倍，聚焦长波起伏。研究近邻有序时须按预期尺度增大 `--k-max`。只取 $0<|\mathbf{k}|\le k_{\max}$，每对正负波矢保留首个非零整数为正的一个。
- 默认 32 个等宽区间，左闭右开，末区间包含上界，略过空箱。`k_mean` 是区间中实际波数的均值。`modes` 是波矢对数。`--per-mode` 给出每个方向的整数指标、分量、模长与 $S$，不能同时指定 `--bins`。
- 低波数模式少，易受盒子形状和大小影响。检查方向、比较不同盒长和独立种子，避免仅凭单峰判断相变。波矢数和帧数都不能直接视为独立样本数。

**Input and units.** A fixed orthorhombic periodic HIVE XYZ or XYZ.gz with `pos`, stable IDs and species. Use $l=0$ in 2D. Both step limits are inclusive. All selected frames carry equal weight even for uneven sampling. Each selected particle has unit weight and contributes to $N$. The output is dimensionless. A single-species selection excludes cross terms and uses that species' population. Comparing to experimental intensity requires separate weighting and calibration.

**Grid and interpretation.** The default cutoff is $6\times 2\pi/L_{\rm longest}$ in radians per model length. Use a higher cutoff to probe shorter scales. Each nonzero ± pair contributes once. The default 32 equal-width bins include the lower edge and the final upper edge. Only populated bins appear. Plot `s_k` against `k_mean` and check `modes` for sparse coverage. Use `--per-mode` instead of `--bins` to retain direction. Compare box sizes and independent seeds before making phase claims.

**计算限制 · Limits.** 搜索格点 ≤ 2,000,000，波矢对 ≤ 200,000，粒子数 × 帧数 × 波矢对数 ≤ 500,000,000。超过限制时降低截止值、缩短窗口或缩小粒子选择。Reduce the cutoff, frame window or particle count if the requested grid or phase count exceeds these limits. The native trajectory reader also enforces a 256 MiB input limit.

## 核验 · Checks

[freud 的直接求和定义](https://freud.readthedocs.io/en/stable/modules/diffraction.html#freud.diffraction.StaticStructureFactorDirect)给出了三维参考。HIVE 按同一密度振幅公式独立实现二维和三维算法。[交叉测试](../tools/test_native_scattering.py)在三维硅轨迹上按 freud 实际选取的波矢和分箱对照，在二维矩形膜上用 NumPy 对所有正负波矢和粒子对独立求和。

The checks compare the same sampled wavevectors and bin edges in 3D with freud, and use a full NumPy pair sum on a 2D film. Run from the repository with NumPy, freud-analysis and `HIVE_BIN` pointing to the built binary.

```sh
cargo test --locked -p hive-analytics --lib scattering
python -m unittest discover -s tools -p test_native_scattering.py -v
```
