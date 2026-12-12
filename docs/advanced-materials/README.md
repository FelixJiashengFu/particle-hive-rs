# 前沿材料预设 · Advanced materials

打开 **预设 → 前沿材料**。先试 **21**，在「参数」中拖动 `lambda`，观察蜂窝六元环的形变。想看孔道里的运动，选择 **25**，橙色粒子是客体。点击「全部」回到完整目录。

Select **Presets → Advanced materials**. Start with **21** and vary `lambda` to change the resistance to bending. For **25**, follow the orange guests in the pores. Select **All** to return to the full catalog.

**版本要求 / Compatibility** · 请使用能列出 21–30 的构建。v0.9.0 不识别 `simulation.initialCell`，单独导入 YAML 可能会随机放置粒子。Use a build that lists 21–30. The v0.9.0 binary can silently ignore the initial cell and randomize the positions.

```sh
# From the repository root
cargo build --locked --release -p hive-app
bin=./target/release/particle-hive-rs
"$bin" presets
"$bin" gui --lang zh --preset 21
```

## 结构与调参 · Structures and controls

| [21 · 石墨烯 / Graphene](../../presets/21_graphene.yml) | [22 · 单层 MoS₂ / Monolayer](../../presets/22_mos2.yml) | [23 · 钙钛矿 / CsPbBr₃](../../presets/23_cspbbr3.yml) |
| :---: | :---: | :---: |
| ![Honeycomb sheet](21.webp) | ![S–Mo–S slab](22.webp) | ![Cubic perovskite](23.webp) |
| [24 · 高熵合金 / Cantor alloy](../../presets/24_cantor_alloy.yml) | [25 · 多孔框架 / Porous COF](../../presets/25_cof_pores.yml) | [26 · 超材料 / Kagome](../../presets/26_kagome.yml) |
| ![FCC alloy](24.webp) | ![Guest beads inside pores](25.webp) | ![Kagome network](26.webp) |

实测画面使用 Apple M2 GPU、种子 42、步数 260。每张图的标题链接到对应 YAML。Images use the default sliders, seed 42 and step 260 on an Apple M2 GPU. Use the linked YAML files to inspect all parameters.

| 预设 | 从哪里看 · What to inspect | 结构依据 · Structural reference |
| --- | --- | --- |
| 21 | 平面碳网每个碳有三个近邻。三体项偏好 120°。比较 `lambda` 较小时六元环的形变。Vary the Stillinger–Weber angular penalty in a planar sheet. | [Graphene honeycomb](https://doi.org/10.1063/1.2774096) |
| 22 | 切到 XZ 视图看两层硫夹一层钼。每个 Mo 与上下各三个 S 相邻。Change the Mo–S spring stiffness and inspect the two sulfur planes in side view. | [Trigonal prismatic coordination](https://pubs.rsc.org/en/content/articlehtml/2023/na/d3na00741c) |
| 23 | 绿色 Br 连接相邻的 Pb 位点。调低 Cs–Br 刚度，看紫色 Cs 的振动范围。The starting cell is an ideal cubic reference. The real material has temperature-dependent polymorphs. | [CsPbBr₃ phases](https://www.nature.com/articles/s41467-018-04073-3) |
| 24 | 面心立方格点由五种元素各占 100 个。改变种子会重新排布元素。Vary the Cr–Ni well depth at fixed seed to isolate the change in nearest-neighbor distances. | [Equiatomic FCC Cantor alloys](https://www.sciencedirect.com/science/article/pii/S0079642520301183) |
| 25 | 初始每个方孔有一个橙色客体。选择 Guest 和 Link，将接触半径设为 1.55。The beads move, including the framework. The drawn lines do not act as solid walls. | [Square-net covalent organic frameworks](https://pubmed.ncbi.nlm.nih.gov/35068156/) |
| 26 | 每个节点与四个近邻组成共顶点三角形。改变弹簧刚度，比较边长波动。The network represents mechanical motion only. Connections follow a distance cutoff. | [Kagome spring networks](https://journals.aps.org/prl/abstract/10.1103/PhysRevLett.103.205503) |

**模型边界** · 晶格来自初始条件。这些是约化单位下的教学模型，参数未经材料实验标定。简谐壳层用于小振动，超出截断距离后相互作用消失。不能据此认定发生了自组装、相变、化学断键或吸附平衡，也不能推算带隙、器件效率或真实弹性常数。

**Interpretation** · The cells impose the starting structures. All parameters are illustrative and use reduced units. Harmonic shells model small displacements and switch off beyond their cutoffs. These short trajectories cannot establish self-assembly, phase stability, chemical bond breaking or equilibrium uptake. They provide no electronic or calibrated mechanical properties.

## 四种对照结构 · Four additional structures

| [27 · h-BN](../../presets/27_hbn_sheet.yml) | [28 · Diamond](../../presets/28_diamond.yml) | [29 · CaF₂](../../presets/29_fluorite.yml) | [30 · NiAl](../../presets/30_nial_b2.yml) |
| :---: | :---: | :---: | :---: |
| ![Alternating honeycomb](27.webp) | ![Diamond cell](28.webp) | ![Fluorite lattice](29.webp) | ![B2 order](30.webp) |

- **27** · 比较 B 和 N 各自的近邻，检查二元蜂窝的三配位。Inspect the two sublattices of [hexagonal boron nitride](https://www.nature.com/articles/s41467-026-76612-2). The reduced model has harmonic first and second shells.
- **28** · 金刚石以两个错开四分之一体对角线的面心立方子晶格为起点。The [diamond basis](https://materials.duke.edu/XCOURSES/ME550.SS1_2021/B_lattice.pdf#page=52) uses a tetrahedral angular penalty. See the low-stiffness control below.
- **29** · 各 Ca 周围有 8 个 F，反向为 4。The [fluorite structure](https://openstax.org/books/chemistry-atoms-first/pages/10-6-lattice-structures-in-crystalline-solids) is represented by neutral springs. Charge compensation and ionic conduction are outside its scope.
- **30** · 检查 [NiAl 的 CsCl 型结构](https://www.osti.gov/servlets/purl/1037881#page=120)的两个子晶格。Select Ni alone to resolve a mode that cancels for equal weights. [Lab instructions](../MATERIALS-LAB.md)

**28 的弱角度项测试 / Weak-angle control.** 用种子 17、42、73 各计算 6,000 步，舍弃前 1,200 步，保留 12 帧。在半径 1.85 内，角度强度 8 时的平均非四配位比例为 68.50%，强度 12、16、20、28 时为 0%。低端键角分布包含近邻重排，不能当成微小热振动或材料相变的证明。The lowest setting changes the first shell in these short trajectories. Do not infer a transition point, equilibrium property or a physical threshold for diamond.

```sh
"$bin" lab --preset 28 --values 8,12,16,20,28 --seeds 17,42,73 \
  --steps 6000 --discard 1200 --samples 12 --out diamond-check
```

## 同种子对照 · Matched-seed checks

每组只改变表中的一个参数。每个端点独立运行三个种子，取每条轨迹 8 帧的平均，再对三个种子求平均。[逐种子数据 / Per-seed results](measurements.csv)

| ID | 参数路径（前加 `interactions.`）· Parameter | 两端取值 · Settings | 帧内统计量 · Per-frame metric | 低端 → 高端 · Means |
| --- | --- | --- | --- | ---: |
| 21 | `stillinger_weber.C-C-C.lambda` | 4 → 65 | 相对 120° 的角度均方根偏差 / RMS angular deviation, C–C < 1.85 | 5.936° → 1.781° |
| 22 | `harmonic.Mo-S.k` | 30 → 160 | Mo–S 距离标准差 / distance SD, r < 2.22 | 0.03350 → 0.01671 |
| 23 | `harmonic.Cs-Br.k` | 2 → 24 | 去除整体平移后 Cs 的均方根位移 / drift-corrected Cs RMS displacement | 0.15374 → 0.05198 |
| 24 | `lennardJones.Cr-Ni.epsilon` | 0.5 → 2 | Cr–Ni 平均距离 / mean distance, r < 2.04 | 1.70080 → 1.69796 |
| 25 | `morse.Link-Guest.De` | 0 → 2 | 每个客体的连接体近邻数 / Link neighbors per Guest, r < 1.55 | 0.953 → 1.753 |
| 26 | `harmonic.Joint-Joint.k` | 18 → 120 | 三角形边长标准差 / edge-length SD, r < 2.42 | 0.04252 → 0.01652 |

Use the CPU backend with seeds 17, 42 and 73. Start each run from the preset, sample every 250 steps and average steps 1,250 through 3,000 inclusive. Use minimum-image distances and population standard deviations. For 21, take all three unordered neighbor angles per carbon. For 23, subtract the frame-wide arithmetic mean displacement from each unwrapped displacement relative to step zero before taking the Cs RMS. The small response in 24 concerns spacing, not evidence of chemical ordering.

下面以 25 为例。导出轨迹时保留第 0 步作参考，比较第 1,250 至 3,000 步，每隔 250 步取一帧。距离使用最近镜像。标准差按总体计算。23 使用展开坐标的位移并减去全体粒子的平均位移。24 中距离的微小变化不能说明发生了化学有序化。

```sh
for seed in 17 42 73; do
  for de in 0 2; do
    stem="cof-$seed-$de"
    "$bin" run --preset 25 --backend cpu --seed "$seed" --steps 3000 \
      --set "interactions.morse.Link-Guest.De=$de" --xyz-every 250 \
      --materials-species-a Guest --materials-species-b Link --materials-cutoff 1.55 \
      --out-xyz "$stem.xyz" --out-json "$stem.json"
  done
done
```

JSON 中的 `materials.coordination_a` 是末帧读数。表中取多帧均值，需从 XYZ 按上述时间窗计算。The JSON summary reports the last frame. Compute the multi-frame average from the XYZ trajectory.

## 自定义晶胞 · Editing the initial cell

`simulation.initialCell` 使用正交盒子。三个方向的晶胞尺寸等于盒长分别除以 `repeat`。所有 `at` 均为单个晶胞内的分数坐标，范围为左闭右开区间 [0, 1)。改变晶胞数时需同步修改粒子总数和相应的盒长，保持晶格间距。下例是预设 24 的定位方式。

```yaml
simulation:
  count: 500
  threeDimensions: true
  size: { width: 12, height: 12, depth: 12 }
  initialCell:
    repeat: [5, 5, 5]
    sites:
      - { at: [0.25, 0.25, 0.25] }
      - { at: [0.25, 0.75, 0.75] }
      - { at: [0.75, 0.25, 0.75] }
      - { at: [0.75, 0.75, 0.25] }
```

- `count` 等于位点数乘三个重复次数的乘积。二维模型的 z 重复次数为 1，z 坐标为 0。The count must equal the number of sites times the product of the three positive repeats. In 2D use one z repeat and z = 0.
- 每个位点都写 `species` 时按指定元素重复放置。全部省略时根据 `distribution` 和种子打乱物种。Either label every site, which fixes occupancy independently of distribution weights, or leave all unlabelled for seeded assignment.
- 禁止与 `initialLattice: true` 同时使用。先执行 `validate`，再检查最近邻距离。Do not combine both lattice modes. Validate the YAML and check separations before running. The cell fixes initial positions only.
