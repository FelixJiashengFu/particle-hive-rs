# Architecture Guide / 架构设计文档

> 🌐 [English README](../README.md) | [简体中文 README](../README.zh-CN.md) | **Architecture Guide** | [⬇️ v0.3.0 Release](https://github.com/FelixJiashengFu/particle-hive-rs/releases/latest)
>
> **particle-hive-rs** — 基于 Rust (`wgpu 30` + `egui 0.38`) 的新一代 GPU 力场与分子动力学交互式仿真平台。  
> **particle-hive-rs** — A next-generation GPU force-field & molecular dynamics interactive simulator in Rust (`wgpu 30` + `egui 0.38`).

---

## 1. 四 Crate 分层架构 / Four-Crate Workspace Architecture

### 中文说明
整个工作区划分为四个职责正交的 crate，严格隔离数学真值、分析算法、GPU 计算/渲染与桌面交互界面：

1. **`crates/hive-core`**（纯物理配置、势能真值与 CPU 参考求解器）
   - [config.rs](../crates/hive-core/src/config.rs)：定义 `SimulationConfig`、`SimSettings`、3 种边界条件（`Periodic` / `SoftWall` / `Reflect`）、3 种积分器（`VelocityVerlet` / `Langevin` / `Minimize`）、4 种控温器（`None` / `Berendsen` / `Langevin` / `NoseHoover`）、`RuntimeOverrides`、多阶段退火 `AnnealStage`、化学反应 `ReactionDef`、动态成键规则 `BondRule`，以及将任意 `minGridSize` 自动缩放至 `MAX_GRID_CELLS = 262,144` 以内的 `effective_grid()`。
   - [potentials.rs](../crates/hive-core/src/potentials.rs)：实现 9 种两体势、3 体 `StillingerWeber` 解析梯度及 5 种外力场，采用统一符号约定 $`F(r) = -\mathrm{d}V/\mathrm{d}r`$ （沿着 $`\mathbf{x}_i - \mathbf{x}_j`$ 为正表示排斥）。
   - [gpu_types.rs](../crates/hive-core/src/gpu_types.rs)：定义与 WGSL 逐字节对齐的 `#[repr(C)]` `Pod + Zeroable` GPU 数据结构。
   - [yaml_compat.rs](../crates/hive-core/src/yaml_compat.rs)：100% 兼容上游 `0ffz/particle-hive` YAML，支持 `!param;min=...;max=...` 标签预处理提取、UTF-8 BOM 与多语言注释、两种 `interactions` 嵌套顺序、`coulomb` 别名及语义校验。
   - [cpu_sim.rs](../crates/hive-core/src/cpu_sim.rs)：基于 Rayon + 空间网格的 CPU 参考引擎 `CpuSimulation`，用于硬件无关仿真与 GPU 数值一致性交叉验证。
2. **`crates/hive-analytics`**（实时统计物理与轨迹分析）
   - 提供热力学量（[thermo.rs](../crates/hive-analytics/src/thermo.rs)）、速率分布与麦克斯韦–玻尔兹曼对比（[velocity.rs](../crates/hive-analytics/src/velocity.rs)）、MIC 径向分布函数 $`g(r)`$ （[rdf.rs](../crates/hive-analytics/src/rdf.rs)）、基于 `orig_id` 的均方位移 MSD 与扩散系数（[msd.rs](../crates/hive-analytics/src/msd.rs)）、2D $`\psi_4/\psi_6`$ 与 3D Steinhardt $`q_4/q_6`$ （[order.rs](../crates/hive-analytics/src/order.rs)）、通用空间网格 DBSCAN 聚类（[clustering.rs](../crates/hive-analytics/src/clustering.rs)）、MIC 成键检测（[bonds.rs](../crates/hive-analytics/src/bonds.rs)）以及 Extended XYZ / CSV / JSON 导出（[export.rs](../crates/hive-analytics/src/export.rs)）。
3. **`crates/hive-gpu`**（`wgpu 30` WGSL 计算管线与 3D 离屏光线球渲染器）
   - [compute.rs](../crates/hive-gpu/src/compute.rs) 与 [engine.rs](../crates/hive-gpu/src/engine.rs)：管理双缓冲粒子状态、动态偏置均匀缓冲区环（64 槽位批量步进）、GPU 树形归约、多级 Blelloch 前缀和空间哈希，以及实时着色/成键提取。
   - [prefix_sum.rs](../crates/hive-gpu/src/prefix_sum.rs)：零 CPU 回传的 3 级 Blelloch 排他前缀和管线（支持最高 $`512^3`$ 个元素）。
   - [renderer.rs](../crates/hive-gpu/src/renderer.rs) 与 [camera.rs](../crates/hive-gpu/src/camera.rs)：渲染至自持 `Rgba8Unorm` + `Depth32Float` 离屏纹理，供 `egui_wgpu::CallbackTrait` 与无头 PNG 导出共享完全一致的渲染管线。
4. **`crates/hive-app`**（双模式 CLI + Pro Scientific Studio 桌面前端）
   - 二进制程序 `particle-hive-rs`（[main.rs](../crates/hive-app/src/main.rs)、[cli.rs](../crates/hive-app/src/cli.rs)、[headless.rs](../crates/hive-app/src/headless.rs)、[studio_app.rs](../crates/hive-app/src/studio_app.rs)）同时支持交互式 `eframe`/`egui_plot` 工作室与 `run` / `bench` / `render` / `validate` / `presets` 无头命令行模式。

### English Overview
The workspace separates physics ground truth, statistical analytics, GPU compute/rendering, and desktop/CLI presentation into four orthogonal crates:

1. **`crates/hive-core`**: Pure-Rust simulation model (`config.rs`), exact force/potential math (`potentials.rs`), 16-byte-aligned GPU ABI types (`gpu_types.rs`), `0ffz/particle-hive`-compatible UTF-8-safe YAML parser (`yaml_compat.rs`), deterministic initializer (`init.rs`), 10 embedded presets (`presets.rs`), and the Rayon spatial-grid reference solver `CpuSimulation` (`cpu_sim.rs`).
2. **`crates/hive-analytics`**: Statistical mechanics and structural post-processing (`thermo.rs`, `velocity.rs`, `rdf.rs`, `msd.rs`, `order.rs`, `clustering.rs`, `bonds.rs`, `export.rs`) backed by a dense+hash MIC spatial accelerator (`spatial.rs`).
3. **`crates/hive-gpu`**: `wgpu 30` GPU simulation engine (`GpuSimulation`), multi-level Blelloch prefix sum (`PrefixSumPipeline`), 3D/2D camera & ray-sphere picking (`Camera3D`), and shared offscreen renderer (`SceneRenderer`).
4. **`crates/hive-app`**: Binary `particle-hive-rs` exposing both the `eframe` + `egui` + `egui_plot` Scientific Studio GUI and headless `run` / `bench` / `render` / `validate` / `presets` subcommands.

```mermaid
flowchart LR
    Core["hive-core (Config, Potentials, YAML, CpuSimulation)"]
    Analytics["hive-analytics (Thermo, RDF, MSD, Order, DBSCAN, I/O)"]
    Gpu["hive-gpu (WGSL Compute, Blelloch Scan, SceneRenderer)"]
    App["hive-app (particle-hive-rs CLI + egui Studio)"]

    Core --> Analytics
    Core --> Gpu
    Core --> App
    Analytics --> App
    Gpu --> App
```

---

## 2. GPU 内存布局与 WebGPU 8-Buffer 约束 / GPU Memory Layout & WebGPU 8-Storage-Buffer Contract

### 中文说明
所有跨 CPU/WGSL 共享的结构体在 [gpu_types.rs](../crates/hive-core/src/gpu_types.rs) 与 [types.rs](../crates/hive-gpu/src/types.rs) 中均按 16 字节（`vec4<f32>` / `vec4<u32>` / `vec4<i32>`）严格对齐，并通过 `bytemuck::{Pod, Zeroable}` 与测试期字节大小断言保证一致：

| 结构体 | 大小 (Bytes) | 存储位置 / 用途 |
| --- | ---: | --- |
| `ParticleGpu` | 64 | `pos_radius`, `vel_inv_mass`, `force_pot`, `meta [type_id, orig_id, cluster_id, flags]` |
| `AuxParticleGpu` | 16 | `[unwrapped_x, unwrapped_y, unwrapped_z, local_count]`（用于 MSD 与 Tersoff 配位数） |
| `SpeciesGpu` | 144 | 物种颜色、质量/逆质量/半径/电荷、`convertTo` 规则、5 种个体外力参数 |
| `PairInteractionGpu` | 224 | $`N_{\text{sp}} \times N_{\text{sp}}`$ 查表：9 种两体势参数、Stillinger–Weber 参数与成键渲染规则 |
| `SimUniformsGpu` | 240 | 网格维度、步数/种子、积分器/控温器/边界模式、时间步、鼠标笔刷与全局外力 |
| `GpuStatsOut` | 16 | GPU 归约输出 `[sum_v2, sum_ke, sum_pe, sum_virial]` |
| `ReactionRuleGpu` | 32 | 临近双分子反应 `[reactant_a, reactant_b, product_a, product_b]` 与 `[cutoff, prob, barrier, 0]` |
| `VisualUniformsGpu` | 80 | 染色模式、科学色表、手动值域、球体缩放、光照与环境雾化参数 |
| `CameraUniformsGpu` | 336 | `view`, `proj`, `view_proj`, `inv_proj` 及相机基向量与视口尺寸 |
| `BondInstanceGpu` | 48 | `[pos_a, radius]`, `[pos_b, bitcast(style)]`, `[r, g, b, a]` |
| `DrawIndirectArgsGpu` | 16 | 间接绘制参数（72 顶点 12 棱柱圆柱 × 原子计数的 `instance_count`） |
| `ThermoStateGpu` | 32 | Nose–Hoover $`\xi`$ 、控温缩放因子及着色器自动归一化 `[min, max]` |

为遵守 WebGPU 标准对**单次计算着色器阶段最多 8 个 Storage Buffer**的硬限制，[compute.rs](../crates/hive-gpu/src/compute.rs) 将整个计算管线拆分为独立绑定组，每个组绑定数量如下：
- `bgl_spatial_hash`：7 个 Storage Buffer
- `bgl_verlet`：3 个 Storage Buffer
- `bgl_local_count`：4 个 Storage Buffer
- `bgl_forces`：8 个 Storage Buffer（`particles_in`, `aux_in`, `particles_out`, `cell_offsets`, `cell_counts`, `species`, `pair_table`, `virial_out`）
- `bgl_reduce`：5 个 Storage Buffer
- `bgl_reactions`：7 个 Storage Buffer
- `bgl_color`：7 个 Storage Buffer
- `bgl_bonds`：6 个 Storage Buffer

### English Summary
Every shared CPU/WGSL structure uses strict 16-byte `vec4` fields verified by `bytemuck` and unit-test size checks (`ParticleGpu` 64 B, `AuxParticleGpu` 16 B, `SpeciesGpu` 144 B, `PairInteractionGpu` 224 B, `SimUniformsGpu` 240 B, `GpuStatsOut` 16 B, `ReactionRuleGpu` 32 B, `VisualUniformsGpu` 80 B, `CameraUniformsGpu` 336 B, `BondInstanceGpu` 48 B, `DrawIndirectArgsGpu` 16 B, `ThermoStateGpu` 32 B). Every compute bind-group layout in [compute.rs](../crates/hive-gpu/src/compute.rs) uses at most 8 storage buffers (`bgl_forces` = 8, `bgl_spatial_hash`/`bgl_reactions`/`bgl_color` = 7, `bgl_bonds` = 6, `bgl_reduce` = 5, `bgl_local_count` = 4, `bgl_verlet` = 3), guaranteeing full WebGPU compliance alongside native Vulkan/DX12/Metal execution.

---

## 3. 每步 WGSL 计算流水线与多级 GPU Blelloch 前缀和 / Per-Step Compute Pipeline & Multi-Level Blelloch Scan

### 中文说明
`GpuSimulation::step(passes)` 通过包含 64 个动态偏置槽位的 `uniform_ring`（[engine.rs](../crates/hive-gpu/src/engine.rs)）将多达 64 个连续物理步打包进单次 `wgpu::CommandEncoder` 提交，避免 CPU–GPU 频繁同步。单步执行顺序如下：

1. **`verlet_half.wgsl`（前半步积分与连续坐标追踪）**：
   - 支持 `VelocityVerlet`（半步踢 + 全步漂移）、`Langevin` BAOAB（`B -> A -> O(PCG+Box-Muller) -> A`）与 `Minimize`（最速下降）。
   - 在周期包裹之前更新 `AuxParticleGpu.unwrapped_local.xyz`，从而确保即使粒子反复穿越周期边界，MSD 与扩散系数 $`D`$ 仍保持连续精确。
   - 执行 `Periodic`、`SoftWall`（位置夹紧）或 `Reflect`（位置与速度镜面反射）。
2. **`spatial_hash.wgsl` + `prefix_sum.wgsl`（全 GPU 零回传空间哈希重排）**：
   - `zero_cells` 清零 `cell_counts` 与 `cell_cursor`（网格总单元数经 `effective_grid()` 上限控制在 `262,144` 以内）。
   - `count_cells` 原子累加每个网格单元的粒子计数。
   - [prefix_sum.rs](../crates/hive-gpu/src/prefix_sum.rs) 调度 256 线程/工作组（每组处理 512 元素）的 3 级 **Blelloch 排他前缀和**：
     - 1 级（ $`\le 512`$ 单元）：仅执行 `scan_blocks`。
     - 2 级（ $`\le 262,144 = 512^2`$ 单元）：`scan_blocks(L0) -> scan_blocks(L1 sums) -> add_offsets(L0)`。
     - 3 级（支持最高 $`512^3 = 134,217,728`$ 单元）：递归增加 L2 扫描与 L1 偏置回加。
   - `scatter_particles` 使用 `atomicAdd(&cell_cursor[cid], 1u)` 将 `particles_a` 与 `aux_a` 并行重排到单元连续的 `particles_b` 与 `aux_b` 中，同时完整保留 `meta.y = orig_id` 与 `meta.z = cluster_id`。
3. **`local_count.wgsl`（按需局部配位数）**：
   - 当启用 `TersoffSimple`、`StillingerWeber` 或 `Neighbors` 染色模式时运行，遍历 $`3^d`$ 邻近单元（在 `nx < 3` 的小周期盒上自动收缩为 `0..nx` 避免重复计数），累加平滑截断权重 $`f_c(r)`$ 至 `aux_b.w`。
4. **`forces_and_step.wgsl`（力场计算与后半步积分）**：
   - 对 $`3^d`$ 邻域内的非自相互作用粒子计算全部 **9 种两体势**、**真 3 体 Stillinger–Weber**（每粒子在局部寄存器缓存最多 32 个 SW 邻居，无原子操作分别累加作为顶点和作为臂的力与能量）、**5 种个体外力**、**SoftWall WCA 边界力**以及**交互式鼠标笔刷**（`Attract` / `Repel` / `Vortex` / `Heat` / `Freeze`）。
   - 执行力裁剪与后半步速度更新，并将重排后的粒子写入 `particles_a`（同时将更新后的 `aux_b` 拷回 `aux_a`）。
5. **`reduce_stats.wgsl`（树形统计归约与控温器）**：
   - 两级工作组树形归约计算出 `GpuStatsOut = [sum_v2, sum_ke, sum_pe, sum_virial]`。
   - 若 `VelocityVerlet` 下启用了 `Berendsen`、`NoseHoover` 或 `Langevin` 控温器，先由 `thermostat_compute_scale` / `thermostat_apply` 缩放速度并再次归约统计量，保证观测到的 $`T, K, P`$ 为控温后瞬时值。
6. **`reactions.wgsl`（周期性反应通道）**：
   - 每 `conversion_rate` 步运行：`zero_claims` 清零声明数组；`apply_pair_reactions` 采用严格 `id < j` 序与双端 CAS 互斥声明（`atomicCompareExchangeWeak`）消除死锁/竞争，执行 `A + B -> C + D`（可选动能势垒检测）；`apply_convert_to` 处理未参与双分子反应粒子的单分子 `convertTo` 衰变。

### English Pipeline Summary
`GpuSimulation::step` packs up to 64 timesteps per `CommandEncoder` submission via a dynamically offset `uniform_ring` buffer:

```mermaid
flowchart TD
    S0["1. verlet_half.wgsl (Half-kick / BAOAB / Minimize + unwrapped_local + BC)"]
    S1["2. spatial_hash.wgsl (zero_cells -> count_cells)"]
    S2["3. prefix_sum.wgsl (Multi-level Blelloch exclusive scan <= 262,144 cells)"]
    S3["4. spatial_hash.wgsl (scatter_particles into cell-contiguous buffers)"]
    S4["5. local_count.wgsl (Optional Tersoff / Neighbors coordination sum)"]
    S5["6. forces_and_step.wgsl (9 Pairwise + 3-body SW + 5 External + SoftWall + Brush + 2nd kick)"]
    S6["7. reduce_stats.wgsl (Workgroup tree reduction + Optional Berendsen / Langevin / NoseHoover)"]
    S7["8. reactions.wgsl (Every conversion_rate steps: CAS pair reactions + convertTo)"]

    S0 --> S1 --> S2 --> S3 --> S4 --> S5 --> S6 --> S7
```

Every compute entry point starts with an explicit bounds guard (`if (id >= uniforms.counts.x) { return; }`) so `particle_count < 64` (including `0, 1, 2, 7, 31`) never reads or writes out of bounds.

---

## 4. 3D 光线追踪球替身与间接绘制渲染管线 / Offscreen 3D Ray-Impostor & Indirect Bond Rendering

### 中文说明
[renderer.rs](../crates/hive-gpu/src/renderer.rs) 维护独立的 `Rgba8Unorm` 颜色纹理（`RENDER_ATTACHMENT | TEXTURE_BINDING | COPY_SRC`）与 `Depth32Float` 深度纹理，确保硬件深度测试精确，且**桌面实时视口与无头 PNG 导出共用同一套渲染代码**：

1. **GPU 染色与键提取（渲染前计算通道）**：
   - [color_and_bonds.wgsl](../crates/hive-gpu/src/shaders/color_and_bonds.wgsl)：对于标量着色模式（`Speed` / `Force` / `PotentialEnergy` / `Neighbors` / `OrderParam`），先经双级工作组归约自动计算 `[min, max]`，再通过与 CPU 完全一致的 6 档科学色表（`Inferno`, `Viridis`, `Plasma`, `Magma`, `Turbo`, `Coolwarm`）写出 `particle_colors`；`Cluster` 模式采用黄金比 $`\varphi \approx 0.61803399`$ 散列离散簇编号，`Type` 模式直接读取物种 sRGB 颜色。
   - [extract_bonds.wgsl](../crates/hive-gpu/src/shaders/extract_bonds.wgsl)：重置间接绘制参数（72 顶点 12 边形圆柱），遍历邻近单元并**直接对比未包裹世界坐标距离**（自然跳过跨越周期边界的成键连线），将键段写入 `bond_instances` 并原子递增 `bond_indirect.instance_count`（上限 `MAX_GPU_BONDS = 262,144`）。
2. **解析光线–球体交点渲染（[impostor_sphere.wgsl](../crates/hive-gpu/src/shaders/impostor_sphere.wgsl)）**：
   - 每个粒子仅实例化一个 6 顶点的视空间扩展四边形；片元着色器在视图空间解析求交视线与球面（支持透视与正交投影），写出精确透视 `frag_depth` 以实现粒子、键与边框的正确遮挡。
   - 光照模型在**线性色彩空间**计算：主/辅双方向 Blinn-Phong 漫反射与高光（48 次幂）+ Fresnel 边缘光 + 半球环境光遮蔽（AO）+ 指数距离雾化，最后转回 sRGB 输出；隐藏虚拟位点（`radius == 0`，如水模型 TIP5P 的孤对电子 `L1`/`L2`）默认丢弃，开启 `show_hidden_sites` 时以半透明青色小点显示。
3. **成键圆柱与辅助线框**：
   - [bonds.wgsl](../crates/hive-gpu/src/shaders/bonds.wgsl) 通过 `draw_indirect` 渲染 12 棱柱 3D 圆柱（支持 `Solid` 实线、`Dashed` 虚线氢键与 `Glow` 发光离子键）；[lines.wgsl](../crates/hive-gpu/src/shaders/lines.wgsl) 绘制模拟盒线框、空间哈希网格、交互笔刷环、选中高亮环与运动轨迹（`N <= 8192`）。
4. **合成输出**：
   - GUI 中通过 `egui_wgpu::CallbackTrait::prepare` 录制成键/渲染指令并在 `paint` 阶段调用 [blit.wgsl](../crates/hive-gpu/src/shaders/blit.wgsl)（自动处理目标 sRGB 表面转换）；无头模式直接 `copy_texture_to_buffer` 导出 PNG。

### English Summary
`SceneRenderer` renders into owned `Rgba8Unorm` + `Depth32Float` offscreen targets shared identically between `egui_wgpu::CallbackTrait` and headless `render_to_png`:
- **Colorizer & Indirect Bond Extraction** (`color_and_bonds.wgsl`, `extract_bonds.wgsl`): Workgroup min/max reduction + 6 scientific colormaps + spatial-grid bond extraction that skips PBC-wrapped edges and writes `DrawIndirectArgs` up to `262,144` 12-sided cylinders.
- **Analytic Ray-Sphere Impostors** (`impostor_sphere.wgsl`): View-space analytic ray-sphere intersection writing exact hardware `frag_depth`, shaded in linear color space with dual-light Blinn-Phong, Fresnel rim, hemisphere AO, and exponential distance fog.
- **Bonds, Overlays & Blit** (`bonds.wgsl`, `lines.wgsl`, `blit.wgsl`): Indirect instanced `Solid`/`Dashed`/`Glow` bonds, wireframe overlays/trails, and fullscreen-triangle sRGB-aware blit.

---

## 5. 分析流水线与持久 ID 设计 / Analytics Pipeline & Persistent `orig_id` Design

### 中文说明
由于 GPU 空间哈希每步会按网格单元重排 `particles` 数组顺序，跨时间步与跨线程的分析必须依赖持久粒子标识 `meta[1] = orig_id`：

- **GPU 回读规范化**：`GpuSimulation::readback_snapshot()`（[engine.rs](../crates/hive-gpu/src/engine.rs)）在回读后会按 `orig_id` 排序构建 `ParticleSnapshot`，`MsdTracker`（[msd.rs](../crates/hive-analytics/src/msd.rs)）也显式以 `orig_id` 为哈希键匹配初始未包裹坐标，因此无论粒子如何随单元迁移均不会发生索引错位。
- **GPU 上传逆映射**：`OrderMetrics` 提供 `primary_by_orig_id` / `by_orig_id`（[order.rs](../crates/hive-analytics/src/order.rs)），`dbscan_clusters` 直接输出 `assignments_by_orig_id`（[clustering.rs](../crates/hive-analytics/src/clustering.rs)）；GPU 着色阶段（`color_and_bonds.wgsl`）与 `apply_clusters`（`verlet_half.wgsl`）均通过 `p.p_meta.y`（即 `orig_id`）查表索引，彻底解耦分析顺序与 GPU 空间排序。
- **双后端空间加速器（[spatial.rs](../crates/hive-analytics/src/spatial.rs)）**：分析侧 `SpatialGrid` 在 `Periodic` 模式或包围盒单元数 `<= 262,144` 时使用扁平稠密前缀和数组；当非周期粒子飞散导致范围过大时自动退化为 `HashMap<(i32, i32, i32), Vec<usize>>`，避免内存爆炸。
- **无极点 3D Steinhardt 球谐实现（[order.rs](../crates/hive-analytics/src/order.rs)）**：`local_steinhardt_q4_q6` 直接递推 $`\tilde{P}_l^m(z) = P_l^m(z)/(1-z^2)^{m/2}`$ 并乘以 $`(x + i y)^m`$ ，彻底消除 $`\sin\theta \to 0`$ 的极点奇异与三角函数开销。

### English Summary
Because GPU spatial hashing reorders particle buffers every step, cross-step tracking relies on persistent `orig_id` (`ParticleGpu::meta[1]`):
- `GpuSimulation::readback_snapshot()` sorts readback tuples by `orig_id`, `MsdTracker` maps unwrapped initial positions by `orig_id`, and `dbscan_clusters` / `OrderMetrics::primary_by_orig_id` emit `orig_id`-indexed arrays consumed directly by `apply_clusters` and `color_and_bonds.wgsl`.
- `hive_analytics::SpatialGrid` uses flat dense cell offsets up to `262,144` cells and falls back to sparse coordinate hashing when unbounded non-periodic systems expand.
- 3D Steinhardt $`q_4, q_6`$ evaluates unnormalized $`(x + i y)^m \cdot P_l^m(z)/(1-z^2)^{m/2}`$ recurrences to avoid $`\theta \in \{0, \pi\}`$ pole singularities.

---

## 6. 数值精度、一致性与边界安全保障 / Parity & Numerical Safety Guarantees

### 中文说明
1. **CPU vs GPU 逐模块一致性**：[gpu_parity_and_render.rs](../crates/hive-gpu/tests/gpu_parity_and_render.rs) 在 RTX 2080 上验证了初态 $`t=0`$ 力/势能、9 种两体势、3 体 Stillinger–Weber、5 种外力场、周期/软壁/镜面边界、NVE 能量守恒（漂移 `< 1%`）、Berendsen/Nose–Hoover、双分子催化反应及 `unwrapped_local` 连续性均与 `CpuSimulation` 一致。
2. **修复上游已知隐患**：
   - 全部 WGSL 入口执行 `if (id >= uniforms.counts.x) { return; }` 越界拦截，粒子数 `< 64`（含 `0, 1, 2, 7, 31`）零崩溃、零 NaN。
   - `reduce_stats.wgsl` 全程在 GPU 完成树形归约（`16 B` 读回），彻底消除单帧全量粒子回传瓶颈。
   - `Periodic` 小周期盒当 `nx < 3` 时将邻域偏移钳制到 `0..nx`，杜绝同一邻居单元被重复累加多次。
   - `DBSCAN` 支持 `species_filter: None`（全物种聚类）或任意配置物种，不再硬编码 `"monomer"`。
   - `Buckingham` 在 $`r \lt r_{\min}`$ 处切换为 $`C^1`$ 连续二次软墙，防止传统 `exp-6` 势能短距塌缩。

### English Summary
1. **CPU vs GPU Parity Verification**: [gpu_parity_and_render.rs](../crates/hive-gpu/tests/gpu_parity_and_render.rs) validates on RTX 2080 that initial $`t=0`$ forces/potential energies, all 9 pairwise potentials, 3-body Stillinger–Weber, all 5 external forces, Periodic/SoftWall/Reflect boundaries, NVE energy conservation (`< 1%` drift), Berendsen/Nose–Hoover thermostats, bimolecular catalytic reactions, and `unwrapped_local` continuity match `CpuSimulation`.
2. **Hardened Bounds & Stability Fixes**:
   - Every WGSL compute kernel entry point enforces `if (id >= uniforms.counts.x) { return; }`, ensuring zero panics or `NaN`s for `< 64` particles (`0, 1, 2, 7, 31`).
   - `reduce_stats.wgsl` executes full workgroup tree reductions on-GPU (`16 B` readback) instead of stalling on per-frame full-buffer CPU downloads.
   - `Periodic` small boxes with `nx < 3` clamp neighbor offsets to `0..nx` so neighbor cells are never double-counted.
   - Universal spatial-grid `DBSCAN` supports `species_filter: None` (all species) or any configured species rather than hardcoding `"monomer"`.
   - `Buckingham` transitions smoothly to a $`C^1`$ quadratic repulsive wall below $`r_{\min}`$ to prevent short-range `exp-6` collapse.

---

## 7. 液态玻璃合成器 / Liquid Glass Compositor (v0.3.0)

### 中文说明
v0.3.0 起，仿真画面铺满整个窗口，所有界面（Dock、工具栏、侧栏卡片、状态栏、检视卡片、命令面板、通知）都悬浮其上，由 [`glass.rs`](../crates/hive-gpu/src/glass.rs) 中的 `GlassCompositor` 在 GPU 上绘制为液态玻璃。着色器 [`glass.wgsl`](../crates/hive-gpu/src/shaders/glass.wgsl) 移植自 [Liquid Glass UI](https://github.com/bilalgursen/liquid-glass)（MIT）`engine.ts` 中的透镜着色器：

1. **背景 mip 链**：`prepare` 将离屏场景（`Rgba8Unorm`）复制到 `glass_backdrop` 的第 0 级，再由 [`glass_downsample.wgsl`](../crates/hive-gpu/src/shaders/glass_downsample.wgsl)（双滤波：中心 ×4 + 四角双线性）逐级生成至多 8 级 mip，使任意宽度的磨砂采样代价相同。
2. **实例化玻璃**：每帧最多 `MAX_GLASS_SHAPES = 32` 个圆角矩形，打包为 `GlassShapeGpu`（11 × `vec4`，176 B）上传至 uniform 数组；每个形状一个包含投影余量的四边形，整帧只需一次 `draw(0..6, 0..n)`。
3. **着色流程**（设计单位 du：组件库按 120 单位高的透镜设计；`unit` = 较短边 / 120，夹在 16–96 pt）：圆角矩形 SDF → 斜面高度场 `sqrt(1 − (1 − t)²)` 与有限差分法线 → 边缘弯折 `−dir · refract · edge^1.6` 与 RGB 色散 → 中心放大 → 32 采样黄金角高斯磨砂 → 饱和度 → 顶部反射 → 着色覆盖 → 三层内阴影 → 棚拍式边缘光与 `(1 − n_z)^6` 菲涅尔 → 边缘映射周围画面 → 按压高光 → 暖色焦散 → 描边 → 双层投影。全程使用 sRGB 编码值（与组件库一致），sRGB 渲染目标时在输出端转换为线性预乘颜色。
4. **与 egui 的配合**：egui 侧（[`ui/glass.rs`](../crates/hive-app/src/ui/glass.rs)）的控件把本帧需要的玻璃记录进 `GlassLayer`（以 pt 为单位，透镜 z 序高于面板）；`ScenePaintCallback` 在 `prepare` 中渲染场景并准备玻璃，在 `paint` 中先 blit 场景、再画玻璃——位于所有 egui 图层之下，文字与控件仍由 egui 清晰绘制在上层。
5. **动效**：标签页与工具栏透镜使用组件库的弹簧（`slide` ω = 14、ζ = 0.75；拉伸 `hoverX` ω = 17、ζ = 0.42），按压高光沿用 `LIGHT`（暗色页面强度 0.16 量级）。“减弱动态效果”使所有弹簧直接到位。

### English Summary
From v0.3.0 the scene fills the window and every piece of interface floats over it as liquid glass drawn by `GlassCompositor` ([`glass.rs`](../crates/hive-gpu/src/glass.rs), [`glass.wgsl`](../crates/hive-gpu/src/shaders/glass.wgsl)), a WGSL port of the lens shader of Liquid Glass UI (MIT). Each frame copies the offscreen scene into an 8-level mip chain (dual-filter downsample), uploads up to 32 rounded rectangles as `GlassShapeGpu` (11 × `vec4`, 176 B) and draws them with one instanced call inside the `egui_wgpu` paint callback, under every egui layer. The fragment shader follows the kit: rounded-box SDF, bevel height field and normal, rim bend with RGB split, centre magnify, 32-tap golden-angle frost over the mip chain, saturation, top reflection, tint cover, three inner shading bands, studio rim light with `(1 − n_z)^6` fresnel, rim mirror of the surroundings, press light, warm caustic, rim line and a two-layer drop shadow, all on sRGB-encoded values with a linear-premultiplied conversion for sRGB targets. egui widgets record their glass into a per-frame `GlassLayer` (points, lenses above panels) and keep drawing text and controls on top. Lens motion uses the kit's springs (`slide` ω 14 ζ 0.75, stretch `hoverX` ω 17 ζ 0.42).

```mermaid
flowchart LR
    Scene["render_to_offscreen (Rgba8Unorm)"] --> Copy["copy → glass_backdrop mip 0"]
    Copy --> Down["glass_downsample.wgsl × (mips − 1)"]
    Down --> Paint["paint: blit scene, then glass.wgsl (instanced, ≤ 32 shapes)"]
    Layer["egui widgets → GlassLayer (pt → px)"] --> Paint
    Paint --> Egui["egui meshes: text & controls on top"]
```

Verification: [`tests/wgsl_validation.rs`](../crates/hive-gpu/tests/wgsl_validation.rs) validates every WGSL shader with naga on CPU (run in CI); [`tests/glass_compositor.rs`](../crates/hive-gpu/tests/glass_compositor.rs) renders glass over real simulations and checks that frost lowers luma variance, dark glass stays dark, the shadow darkens what lies below, pixels beyond the shadow are untouched, a press lightens the lens, an opacity of 0 draws nothing and the selection halo appears.

---

## 8. 主题、可停靠面板与统计层 / Themes, Dockable Panels & the Statistics Layer (v0.3.0)

### 中文说明
- **背景着色器**：[`background.wgsl`](../crates/hive-gpu/src/shaders/background.wgsl) 在场景之前绘制全屏背景。`SceneBackground::Styled(BackdropStyle)` 携带三段渐变、柔光（颜色、强度、中心）与 13 种程序化图案之一（PCG 哈希 + 值噪声 fbm：网格、亚麻、纸纹、大理石、木纹、水磨石、炭笔、星空、烛光、雨痕、薄雾、落日、留白）；图案按物理像素尺度（`pattern_scale` = 像素比）绘制，最后加 Bayer 抖动消除色带。`BackgroundUniformsGpu` 共 7 × `vec4`（112 B）。
- **主题与调色板**：[`ui/themes.rs`](../crates/hive-app/src/ui/themes.rs) 定义 30 款主题（6 款工作室 + 页间 PDF 的 24 款）。每款声明明暗极性；`AppearanceState::palette()` 由极性、强调色与背景中段颜色推导出 `Palette`（文字、强调色、语义色、玻璃着色、弹出层底色）。调色板存于线程局部变量，所有控件通过 `theme::text_primary()` 等函数实时读取；主题变化时 `apply_palette` 一次性重设 egui 的 `Visuals`。玻璃材质 `GlassPrefs::material_in` 依调色板着色：浅色主题使用浅色玻璃与更亮的边缘。单元测试保证每款主题正文对面板对比度 ≥ 7:1、次要文字 ≥ 4.5:1。
- **可停靠面板**：[`ui/panels.rs`](../crates/hive-app/src/ui/panels.rs) 是纯几何且有单元测试：`DockLayout::compute(screen, prefs, shown, dragging)` 先由左右两列占满高度，再在两列之间排布顶部 / 底部面板；同侧两面板按 `split` 分屏（权重随 `shown` 渐变，因此一侧收起时另一侧平滑占满）；窄窗口按比例压缩以保留至少 280 pt 的场景；悬浮面板夹在窗口内。交互（把手拖动、落点预览、甩动收起、边缘标签、分隔条、边缘调整）在同一文件中，面板矩形由弹簧（ω 19 ζ 0.86）平滑过渡。空闲区域变化时，`Camera3D::reframe_region` 把视图从旧区域搬到新区域（`frame_in_region` 的逆变换后再正变换），保留用户的旋转、缩放与平移。
- **统计层**：[`stats.rs`](../crates/hive-analytics/src/stats.rs) 在热力学历史上计算块平均标准误差（Flyvbjerg–Petersen，至少 32 块的层级取最大值）、统计低效度、漂移及其标准误差、热容（NVT 总能涨落 / NVE Lebowitz 动能涨落），对 MSD 做线性拟合并求双对数斜率 α，从 `g(r)` 找第一峰 / 第一谷并积分配位数，以 Lorch 窗做 3D 正弦变换或 2D 零阶 Bessel 变换求 `S(q)`，并统计分层密度剖面与分离度。每个函数都有解析可验证的测试（AR(1) 序列的低效度、理想气体热容、已知 D 与 α、J₀ 数值、理想气体 `S(q) ≡ 1`、完全分离 / 完全混合）。

### English Summary
- **Backdrop shader**: [`background.wgsl`](../crates/hive-gpu/src/shaders/background.wgsl) draws the full-screen backdrop before the scene. `SceneBackground::Styled(BackdropStyle)` carries a three-stop gradient, a glow (colour, strength, centre) and one of 13 procedural patterns built from a PCG hash and value-noise fbm, sized in physical pixels (`pattern_scale` = pixels per point) and Bayer-dithered against banding. `BackgroundUniformsGpu` is 7 × `vec4` (112 B).
- **Themes and palettes**: [`ui/themes.rs`](../crates/hive-app/src/ui/themes.rs) defines 30 themes (6 studio + Yejian PDF's 24). Each declares a polarity; `AppearanceState::palette()` derives a `Palette` (text, accent, semantic colours, glass tint, popup fill) from the polarity, the accent and the backdrop's middle stop. The palette lives in a thread-local that every widget reads at run time (`theme::text_primary()` and friends); `apply_palette` restyles egui's `Visuals` once per theme change, and `GlassPrefs::material_in` tints the glass to match (light glass with a brighter rim on light themes). A unit test keeps body text ≥ 7:1 and secondary text ≥ 4.5:1 against its panel on every theme.
- **Dockable panels**: [`ui/panels.rs`](../crates/hive-app/src/ui/panels.rs) is pure, tested geometry: `DockLayout::compute(screen, prefs, shown, dragging)` gives the left and right columns the full height, runs top and bottom panels between them, splits a shared edge by `split` with weights that fade with `shown` (so one panel leaving hands its room to the other smoothly), squeezes everything on narrow windows to keep ≥ 280 pt of scene, and clamps floating panels onto the window. The interaction (grip drag, drop preview, flick-to-hide, peek tabs, divider, edge resize) lives in the same file; panel rects glide on a spring (ω 19, ζ 0.86). When the free region changes, `Camera3D::reframe_region` carries the view from the old region to the new one (the inverse of `frame_in_region`, then the forward map), keeping the user's own orbit, zoom and pan.
- **Statistics layer**: [`stats.rs`](../crates/hive-analytics/src/stats.rs) computes, on the thermodynamic history, block-averaged standard errors (Flyvbjerg–Petersen; the largest estimate among levels with ≥ 32 blocks), the statistical inefficiency, the drift and its standard error, and the heat capacity (NVT total-energy or NVE Lebowitz kinetic-energy fluctuations); it fits the MSD and its log–log exponent α, finds the first shell of `g(r)` and integrates the coordination number, transforms `g(r)` into `S(q)` (3D sine transform, 2D zeroth-order Bessel transform, Lorch window) and bins density profiles with a segregation index. Each piece is tested against an analytic case (the inefficiency of an AR(1) series, an ideal-gas heat capacity, known D and α, J₀ values, `S(q) ≡ 1` for an ideal gas, fully separated versus fully mixed species).
