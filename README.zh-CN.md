<p align="center"><img src="docs/assets/icon.png" width="128" height="128" alt="particle-hive-rs 应用图标"></p>

# particle-hive-rs

🌐 [English](README.md) | **简体中文** | [架构设计文档](docs/ARCHITECTURE.md) | [⬇️ 下载 v0.3.0 Release](https://github.com/FelixJiashengFu/particle-hive-rs/releases/latest)

[![GitHub Release](https://img.shields.io/github/v/release/FelixJiashengFu/particle-hive-rs?label=Release&color=10b981)](https://github.com/FelixJiashengFu/particle-hive-rs/releases/latest)
[![CI](https://github.com/FelixJiashengFu/particle-hive-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/FelixJiashengFu/particle-hive-rs/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

**基于纯 Rust (`wgpu 30` + `egui 0.38`) 的新一代 GPU 力场与分子动力学交互式仿真平台，内置解析 3D 光线追踪球体渲染、真三体角势与实时统计物理分析。**  
**Next-generation GPU force-field & molecular dynamics simulator in pure Rust (`wgpu 30` + `egui 0.38`), featuring analytic 3D ray-cast rendering, true 3-body angular potentials, and real-time statistical mechanics.**

> **v0.3.0 新特性——液态玻璃工作室（Liquid Glass Studio）：** 仿照 [页间 Yejian PDF](https://github.com/FelixJiashengFu/Yejian-PDF) 阅读背景的 **30 款主题**（素色、渐变、纹理、氛围四大类，背景由程序化着色器实时绘制；面板随背景自动切换浅色 / 深色玻璃；8 种强调色；可自定义背景）· **可停靠面板**：拖到任意边缘吸附或悬浮，同侧两面板以分隔条分屏，朝向场景的一边可拖拽调整大小，快速甩向边缘即收起、边缘小标签拉回 · **统计分析层**（块平均误差棒、漂移检验、热容、MSD 拟合扩散系数与反常指数、配位数、结构因子 `S(q)`、密度剖面）——整个界面也重构为悬浮在全窗口仿真画面之上的**液态玻璃**。玻璃着色器移植自 [Liquid Glass UI](https://liquidglass.onemorethink.dev/docs)（MIT）的透镜着色器（WGSL 版）：边缘折射与 RGB 色散、基于实时场景 mip 链的磨砂、边缘高光与菲涅尔、内阴影、暖色焦散、映出相邻粒子的玻璃边缘，以及柔和投影——全部由一次实例化绘制完成。标签页与工具栏的选中项是一枚**随弹簧滑动的玻璃透镜**；另有**命令面板**（`Ctrl/⌘ K`）、**快捷键一览**（`F1`）、**玻璃通知**、可拖拽调宽的侧栏卡片、偏好自动保存、“降低透明度 / 减弱动态效果”、相机**自动旋转**、**跟随粒子**、相机平滑过渡、实时**色标图例**（可锁定范围）、**渐变背景**、**PNG 帧序列录制**、NVE **能量漂移**读数，以及一批问题修复（见 [v0.3.0 更新说明](#v030-更新说明)）。
>
> *v0.2.0：* 实时中英双语界面、系统语言自动检测、`--lang zh|en`、CJK 字体回退与自定义应用图标。

---

## ⬇️ Release 下载与快速启动

可直接从 [**GitHub Releases (v0.3.1)**](https://github.com/FelixJiashengFu/particle-hive-rs/releases/latest) 下载预编译压缩包——每个包均已包含 `particle-hive-rs` 可执行文件、全部 10 个精选 `presets/*.yml` 预设、说明文档与 `LICENSE` 协议。

| 平台 | 架构 / GPU 后端 | 下载归档 |
| --- | --- | --- |
| **Windows** | `x86_64` (Vulkan / DirectX 12) | [`particle-hive-rs-v0.3.1-windows-x86_64.zip`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.1/particle-hive-rs-v0.3.1-windows-x86_64.zip) |
| **macOS** | Apple Silicon `aarch64` (Metal) | [`particle-hive-rs-v0.3.1-macos-aarch64.tar.gz`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.1/particle-hive-rs-v0.3.1-macos-aarch64.tar.gz) |
| **macOS** | Intel `x86_64` (Metal) | [`particle-hive-rs-v0.3.1-macos-x86_64.tar.gz`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.1/particle-hive-rs-v0.3.1-macos-x86_64.tar.gz) |
| **Linux** | `x86_64` (Vulkan)，glibc ≥ 2.39（Ubuntu 24.04 及以上） | [`particle-hive-rs-v0.3.1-linux-x86_64.tar.gz`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.1/particle-hive-rs-v0.3.1-linux-x86_64.tar.gz) |
| **校验文件** | SHA-256 校验和 | [`SHA256SUMS.txt`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.1/SHA256SUMS.txt) |

**解压即运行：**

```powershell
# Windows (PowerShell)
Expand-Archive .\particle-hive-rs-v0.3.1-windows-x86_64.zip -DestinationPath .
cd .\particle-hive-rs-v0.3.1-windows-x86_64
.\particle-hive-rs.exe
```

```bash
# macOS / Linux
tar -xzf particle-hive-rs-v0.3.1-<platform>.tar.gz
cd particle-hive-rs-v0.3.1-<platform>
./particle-hive-rs
```

> **深入了解架构：** 参阅 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) 获取四 Crate 分层设计、WGSL 计算与渲染管线、全 GPU Blelloch 前缀和空间哈希与内存布局细节。本项目受 [0ffz/particle-hive](https://github.com/0ffz/particle-hive) 启发并保持 **100% 向后 YAML 兼容**。

---

## 展示画廊

### 液态玻璃工作室（v0.3.0）

![particle-hive-rs 中文液态玻璃工作室](docs/assets/studio_gui_zh.png)

*仿真画面铺满整个窗口；顶部 Dock、工具栏、面板、相机胶囊与状态栏都以磨砂玻璃悬浮其上，折射并映出下方与周围的粒子（`02_ab_dimers`，`--lang zh`，右侧为分析页的统计摘要：块平均误差、漂移检验与热容）。本节截图在 Mesa 软件光栅器（`llvmpipe`）上录制，因此帧率读数只有个位数；在桌面 GPU 上界面以显示器刷新率运行。*

#### 30 款主题，浅色深色皆可

![30 款主题中的 6 款](docs/assets/studio_themes_grid.png)

*30 款主题中的 6 款（`gui --theme <id>`，或在检视器的“外观”页切换；`particle-hive-rs themes` 列出全部）。主题沿用页间 PDF 的四类阅读背景——素色、渐变、纹理（亚麻、纸纹、大理石、木桌、水磨石、炭黑）与氛围（星空、烛光、雨窗、苔原、落日、留白）——另有六款为粒子而设的工作室主题。浅色主题配浅色玻璃、墨色文字与加深的强调色，对比度经单元测试检查（正文对面板 ≥ 7:1）。*

<details>
<summary><b>“外观”页：色卡、分组筛选、强调色与自定义背景（<code>--theme rice_paper</code>）</b></summary>

![宣纸主题下的外观页](docs/assets/studio_themes.png)

</details>

#### 面板随处停靠

![工作台在左、检视器作为底部抽屉（亚麻主题）](docs/assets/studio_drawer.png)

*按住面板顶端的把手拖动：靠近边缘即吸附停靠（有落点预览），其余位置则悬浮。同一边的两个面板以分隔条分屏；朝向场景的一边可拖拽调整大小；快速甩向边缘即可收起，边缘留下小标签，点击或向内拉即可展开。相机会平滑移动，让场景始终居中于剩余空间。预设布局：`--layout classic | mirrored | bottom-drawer | stacked-right | floating | focus`，或顶栏 ▦ 布局菜单、命令面板。*

<details>
<summary><b>英文界面与命令面板（<code>--lang en</code>，<code>Ctrl/⌘ K</code>）</b></summary>

![particle-hive-rs English Liquid Glass Studio](docs/assets/studio_gui.png)

</details>

<details>
<summary><b>粒子检视卡片、画刷浮层</b></summary>

![检视卡片](docs/assets/studio_inspect.png)

![画刷浮层](docs/assets/studio_brush.png)

</details>

### 自组装与相变高清渲染（`1440×900`，RTX 2080）

| A–B 选择性二聚体 (2D, `800 steps`) | TIP5P 3D 六方冰 Ice Ih (`1500 steps`) |
| :---: | :---: |
| ![A-B Dimers](docs/assets/ab_dimers.png) | ![Water Hexagonal Ice](docs/assets/water_ice.png) |
| 强短程 A–B 莫尔斯成键 + 宽程同种空间位阻屏蔽，自发形成离散 A–B 双原子分子 (`02_ab_dimers.yml`) | 5-位点水分子（O + H1/H2 + 隐藏孤对电子 L1/L2）退火组装为四面体氢键网络 (`03_water_hexagonal_ice.yml`) |

| 胶体岩石盐 → 条纹六方相变 (2D, `1500 steps`) | NaCl 离子晶体自组装 (3D, `1500 steps`) |
| :---: | :---: |
| ![Rocksalt to Striped](docs/assets/rocksalt_striped.png) | ![Ionic NaCl Crystal](docs/assets/ionic_nacl.png) |
| 复现 Pretti 等人 (*Science Advances*, 2019)：高温流体 → 正方岩盐棋盘格 → 条纹六方晶格相变 (`04_rocksalt_striped.yml`) | Na⁺/Cl⁻ WCA 硬核 + 屏蔽 Yukawa 静电相互作用在周期盒中自发结晶 (`07_ionic_nacl_crystal.yml`) |

---

## 与 `0ffz/particle-hive` 的能力对比

| 维度 | `0ffz/particle-hive` | `particle-hive-rs` |
| --- | --- | --- |
| **技术栈与界面** | Kotlin Multiplatform + Kool (JVM Vulkan/OpenGL 与 JS WebGPU) | **纯 Rust (`wgpu 30` + `eframe`/`egui 0.38` + `egui_plot 0.39`)**，原生工作室界面 + 无头 CLI |
| **物理双引擎** | GPU 着色器计算 | **WGSL GPU 计算 + Rayon 多核 CPU 参考引擎 (`CpuSimulation`)**，跨后端严格交叉验证 |
| **两体势能** | 核心两体势（LJ、Morse、简化 Tersoff 等） | **9 种完整两体势**：Lennard-Jones、Morse、TersoffSimple、Yukawa/Coulomb、WCA、Buckingham（含 $`C^1`$ 短距软墙保护）、Harmonic、Mie $`(n, m)`$、Gaussian |
| **多体角势** | 基于配位数的简化 Tersoff | **真三体 Stillinger–Weber**（精确解析梯度，无原子锁 32 邻局部缓存） |
| **个体外力** | 重力 / 常量力 | **5 种外力场**：Gravity、ElectricField、MagneticField (Lorentz)、Vortex、HarmonicTrap |
| **边界条件** | 盒壁 / 软墙约束 | **Periodic（MIC 周期边界 + 连续未包裹坐标）**、**SoftWall (WCA)**、**Reflect（镜面反射）** |
| **积分器与控温** | Velocity Verlet + 目标 $`\langle v^2 \rangle`$ 标定 | **VelocityVerlet / Langevin (BAOAB) / Minimize**；**None (NVE) / Berendsen / Langevin / Nose–Hoover** + 多阶段退火 |
| **化学反应** | 单物种随机 `convertTo` | **`convertTo` + 临近双分子反应 (`A + B → C + D`)**（双端原子 CAS 抢占，支持动能势垒） |
| **空间网格与归约** | CPU 辅助或单帧全量统计回传 (issue #11) | **全 GPU 3 级 Blelloch 排他前缀和**（支持 ≤ `262,144` 单元，零 CPU 回传）+ **GPU 树形归约**（`16 B` 读回） |
| **小体系安全** | `< 64` 粒子调度越界隐患 (issue #8) | 全部计算着色器入口严格拦截 `id >= particle_count`；**已验证 `N ∈ {0, 1, 2, 7, 31}` 零崩溃、零 NaN** |
| **3D 渲染** | Kool 2D/3D 粒子渲染 | **视角空间解析光线球替身 (`frag_depth`)**、双光源 Blinn-Phong + Fresnel + AO + 雾化、**间接绘制 3D 成键圆柱**（`Solid` / `Dashed` / `Glow`） |
| **着色与科学色表** | 基础物种/属性着色 | **7 种着色模式**（`Type`、`Speed`、`Force`、`PotentialEnergy`、`Neighbors`、`Cluster`、`OrderParam`）× **6 种科学色表**（`Inferno`、`Viridis`、`Plasma`、`Magma`、`Turbo`、`Coolwarm`） |
| **统计物理与聚类** | 硬编码 `"monomer"` 聚类目标 | 实时 $`E_k, E_p, E_{\text{tot}}, T, \langle v^2 \rangle, P`$ ；速率直方图 + 2D/3D Maxwell–Boltzmann；MIC $`g(r)`$ ；MSD 与 $`D`$ ；**2D ψ₄/ψ₆ 与 3D Steinhardt q₄/q₆**；**通用空间网格 DBSCAN** |
| **界面语言** | 仅英文界面 | **实时中英双语界面**：工具栏一键切换、自动检测系统语言、`--lang zh\|en` 命令行覆盖、跨平台 CJK 字体回退 |
| **交互界面** | 视口加侧边面板 | **悬浮于全窗口场景之上的液态玻璃**（移植 Liquid Glass UI 着色器）：弹簧透镜标签页与工具栏、命令面板、玻璃通知、粒子检视卡片、偏好保存、降低透明度 / 减弱动态效果 |
| **配置与导出** | YAML 场景 + `!param` 滑块 | **100% 兼容 `0ffz/particle-hive` YAML**（支持 UTF-8 BOM 与多语言注释）+ 实时 YAML 热重载 + **Extended XYZ / CSV / JSON / PNG** |

---

## 实测性能基准（RTX 2080 vs Rayon CPU）

以下数据全部来自发行版二进制 `target\release\particle-hive-rs.exe bench` 在 `10_benchmark_100k` 场景（恒定粒子数密度 2D Morse 氩流体，盒子边长按 $`\sqrt{N}`$ 缩放）上的真实计时输出。测试硬件：**NVIDIA GeForce RTX 2080** GPU 对比 **AMD Ryzen 9 9950X3D（16 核 / 32 线程）** Rayon CPU。

| 粒子数 $`N`$ | 后端 | 步数 | 总耗时 (ms) | 单步耗时 (ms/step) | 吞吐量 (M particle-steps/s) | 同规模 GPU 加速比 |
| ---: | :---: | ---: | ---: | ---: | ---: | :---: |
| `1,000` | GPU (RTX 2080) | 300 | `73.70` | `0.2457` | `4.07` | `0.97×` *（调度开销主导）* |
| `1,000` | CPU (Rayon 32T) | 100 | `23.73` | `0.2373` | `4.21` | `1.00×` |
| `10,000` | GPU (RTX 2080) | 300 | `83.53` | `0.2784` | `35.91` | **`5.30×`** |
| `10,000` | CPU (Rayon 32T) | 100 | `147.50` | `1.4750` | `6.78` | `1.00×` |
| `50,000` | GPU (RTX 2080) | 300 | `245.24` | `0.8175` | `61.17` | — |
| `100,000` | GPU (RTX 2080) | 300 | `422.45` | `1.4082` | **`71.01`** | — |

---

## 数学模型与物理方程

以下全部公式均直接对照 [potentials.rs](crates/hive-core/src/potentials.rs)、[cpu_sim.rs](crates/hive-core/src/cpu_sim.rs)、[forces_and_step.wgsl](crates/hive-gpu/src/shaders/forces_and_step.wgsl)、[verlet_half.wgsl](crates/hive-gpu/src/shaders/verlet_half.wgsl)、[reduce_stats.wgsl](crates/hive-gpu/src/shaders/reduce_stats.wgsl) 及 [crates/hive-analytics/src](crates/hive-analytics/src) 中的实际实现核实。

### 1. 符号与最小镜像约定

对于粒子 $`i`$ 与 $`j`$ ，定义分离向量 $`\mathbf{r}_{ij} = \mathbf{x}_i - \mathbf{x}_j`$ ；在 `Periodic` 边界下沿各激活轴施加最小镜像约定（MIC）：

```math
\Delta x_\alpha \leftarrow \Delta x_\alpha - L_\alpha \operatorname{round}\left(\frac{\Delta x_\alpha}{L_\alpha}\right), \qquad r = \|\mathbf{r}_{ij}\|, \qquad \hat{\mathbf{r}}_{ij} = \frac{\mathbf{r}_{ij}}{r}
```

标量力 $`F(r) \gt 0`$ 表示**排斥**（沿 $`+\hat{\mathbf{r}}_{ij}`$ 推开 $`i`$ ）， $`F(r) \lt 0`$ 表示**吸引**：

```math
F(r) = -\frac{\mathrm{d}V(r)}{\mathrm{d}r}, \qquad \mathbf{F}_{ij} = F(r)\,\hat{\mathbf{r}}_{ij}, \qquad U_i \mathrel{+}= \frac{1}{2}V(r), \qquad W_i \mathrel{+}= \frac{1}{2}r F(r)
```

### 2. 九种两体势能

1. **Lennard-Jones (12-6)**（`lennardJones`）：

```math
V_{\text{LJ}}(r) = 4\varepsilon\left[\left(\frac{\sigma}{r}\right)^{12} - \left(\frac{\sigma}{r}\right)^6\right], \qquad F_{\text{LJ}}(r) = \frac{24\varepsilon}{r}\left[2\left(\frac{\sigma}{r}\right)^{12} - \left(\frac{\sigma}{r}\right)^6\right]
```

*（安全下限 $`r \ge 10^{-4}`$ ；WGSL 着色器额外限制 $`\sigma/r \le 20.0`$ 以防止单精度浮点溢出。）*

2. **Morse**（`morse`，以 $`-D_e`$ 平移使 $`V(\infty) = 0`$ 且 $`V(r_e) = -D_e`$ ）：

```math
V_{\text{Morse}}(r) = D_e\left[\left(1 - e^{-a(r - r_e)}\right)^2 - 1\right], \qquad F_{\text{Morse}}(r) = -2 a D_e e^{-a(r - r_e)}\left(1 - e^{-a(r - r_e)}\right)
```

3. **Simplified Bond-Order Tersoff**（`tersoff_simple`）：  
   平滑截断函数 $`f_c(r)`$ （参数 `cutoffR` $`= R`$ ，`cutoffD` $`= D`$ ）：

```math
f_c(r) = \begin{cases} 1, & r \le R - D \\ \dfrac{1}{2} - \dfrac{1}{2}\sin\left(\dfrac{\pi}{2}\dfrac{r - R}{D}\right), & R - D < r < R + D \\ 0, & r \ge R + D \end{cases}
```

   局部配位数 $`z_i = \sum_{j \ne i} f_c(r_{ij})`$ 与键序因子 $`b_{ij}(z_i) = \left(1 + (\beta z_i)^n\right)^{-1/(2n)}`$ ：

```math
V_{\text{Tersoff}}(r, z_i) = f_c(r)\left(A e^{-\lambda_1 r} - b_{ij}(z_i) B e^{-\lambda_2 r}\right), \qquad F_{\text{Tersoff}}(r, z_i) = -\left.\frac{\partial V_{\text{Tersoff}}}{\partial r}\right|_{z_i}
```

   *（与 `0ffz/particle-hive` 一致，力在固定局部配位数 $`z_i`$ 下对 $`r`$ 求偏导。）*

4. **Screened Coulomb / Yukawa**（`yukawa` / `coulomb`）：  
   若 YAML 使用 `coulomb: { k }` 而未显式给定 `strength`，则自动取 $`S = k q_a q_b`$ 与 $`\kappa = 0`$ 。

```math
V_{\text{Yukawa}}(r) = \begin{cases} S\dfrac{e^{-\kappa r}}{r} - V_{\text{shift}}, & r < r_{\text{cut}} \text{ 或 } r_{\text{cut}} \le 0 \\ 0, & r \ge r_{\text{cut}} > 0 \end{cases}, \qquad F_{\text{Yukawa}}(r) = S\frac{e^{-\kappa r}}{r}\left(\frac{1}{r} + \kappa\right)
```

   其中当 $`r_{\text{cut}} \gt 0`$ 时 $`V_{\text{shift}} = S e^{-\kappa r_{\text{cut}}} / r_{\text{cut}}`$ ，否则为 $`0`$ 。

5. **Weeks–Chandler–Andersen (WCA)**（`wca`）：

```math
r_{\text{cut}} = 2^{1/6}\sigma, \qquad V_{\text{WCA}}(r) = \begin{cases} V_{\text{LJ}}(r) + \varepsilon, & r < r_{\text{cut}} \\ 0, & r \ge r_{\text{cut}} \end{cases}, \qquad F_{\text{WCA}}(r) = \begin{cases} F_{\text{LJ}}(r), & r < r_{\text{cut}} \\ 0, & r \ge r_{\text{cut}} \end{cases}
```

6. **Buckingham (exp-6) 含短距防塌缩软墙**（`buckingham`）：  
   在 $`r \ge r_{\min}`$ 区间为标准 Buckingham 势：

```math
V_{\text{Buck}}(r) = A e^{-Br} - \frac{C}{r^6}, \qquad F_{\text{Buck}}(r) = A B e^{-Br} - \frac{6C}{r^7}
```

   当 $`r_{\min} \gt 0`$ 且 $`r \lt r_{\min}`$ 时，势能连续切换为 $`C^1`$ 二次排斥墙（ $`F_0 = \max(F_{\text{Buck}}(r_{\min}), 10)`$ ），以防止 $`-C/r^6`$ 引起的短距塌缩：

```math
V_{\text{wall}}(r) = V_{\text{Buck}}(r_{\min}) + F_0(r_{\min} - r) + 250(r_{\min} - r)^2, \qquad F_{\text{wall}}(r) = F_0 + 500(r_{\min} - r)
```

7. **Harmonic Spring**（`harmonic`，在 $`r \lt r_{\text{cut}}`$ 或 $`r_{\text{cut}} \le 0`$ 时生效）：

```math
V_{\text{Harm}}(r) = \frac{1}{2}k(r - r_0)^2, \qquad F_{\text{Harm}}(r) = -k(r - r_0)
```

8. **Generalized Mie** $`(n, m)`$（`mie`，若 $`n, m \le 0`$ 或 $`|n - m| \lt 10^{-3}`$ 则回退为 $`(12, 6)`$ ）：

```math
C(n, m) = \frac{n}{n - m}\left(\frac{n}{m}\right)^{\frac{m}{n - m}}, \qquad V_{\text{Mie}}(r) = C\varepsilon\left[\left(\frac{\sigma}{r}\right)^n - \left(\frac{\sigma}{r}\right)^m\right], \qquad F_{\text{Mie}}(r) = \frac{C\varepsilon}{r}\left[n\left(\frac{\sigma}{r}\right)^n - m\left(\frac{\sigma}{r}\right)^m\right]
```

9. **Gaussian Core / Well**（`gaussian`）：

```math
V_{\text{Gauss}}(r) = A \exp\left(-\frac{(r - r_0)^2}{2\sigma^2}\right), \qquad F_{\text{Gauss}}(r) = A \frac{r - r_0}{\sigma^2} \exp\left(-\frac{(r - r_0)^2}{2\sigma^2}\right)
```

### 3. 真三体角势 Stillinger–Weber（`stillinger_weber`）

在截断半径 $`r_{\text{cut}} = a\sigma`$ 内，Stillinger–Weber 同时累加两体项 $`V_2(r)`$ 与顶点 $`i`$ – 邻臂 $`(j, k)`$ 的三体角项 $`V_3(\mathbf{u}, \mathbf{v})`$ （其中 $`\mathbf{u} = \mathbf{x}_j - \mathbf{x}_i`$ 、 $`\mathbf{v} = \mathbf{x}_k - \mathbf{x}_i`$ 、 $`\cos\theta_{jik} = \hat{\mathbf{u}}\cdot\hat{\mathbf{v}}`$ ）：

```math
V_2(r) = \varepsilon A \left[B\left(\frac{r}{\sigma}\right)^{-p} - \left(\frac{r}{\sigma}\right)^{-q}\right]\exp\left(\frac{\sigma}{r - a\sigma}\right)
```

```math
V_3(\mathbf{u}, \mathbf{v}) = \varepsilon \lambda \exp\left(\frac{\gamma\sigma}{r_{ij} - a\sigma} + \frac{\gamma\sigma}{r_{ik} - a\sigma}\right)\left(\cos\theta_{jik} - \cos\theta_0\right)^2
```

`CpuSimulation` 与 `forces_and_step.wgsl` 均计算精确解析梯度 $`\mathbf{F}_j = -\nabla_{\mathbf{u}} V_3`$ 、 $`\mathbf{F}_k = -\nabla_{\mathbf{v}} V_3`$ 与 $`\mathbf{F}_i = -(\mathbf{F}_j + \mathbf{F}_k)`$ ，严格保持动量与 NVE 能量守恒（测试漂移 `< 0.3%`；维里 $`W_3 = \mathbf{u}\cdot\mathbf{F}_j + \mathbf{v}\cdot\mathbf{F}_k`$ ，势能按 $`V_3/3`$ 均分给三个原子）。

### 4. 五种个体外力

1. **Gravity**（`gravity`）： $`\mathbf{F} = m\mathbf{g}`$ ， $`V = -m\mathbf{g}\cdot\mathbf{x}`$ （若仅指定标量 `force`，默认沿 $`Y`$ 轴作用以兼容上游 `ConstantForce`）。
2. **Electric Field**（`electric_field`）： $`\mathbf{F} = q_{\text{eff}}\mathbf{E}`$ ， $`V = -q_{\text{eff}}\mathbf{E}\cdot\mathbf{x}`$ ，其中当 $`|q| \gt 10^{-6}`$ 时 $`q_{\text{eff}} = q`$ ，否则取 $`1`$ 。
3. **Magnetic Field**（`magnetic_field`）：Lorentz 力 $`\mathbf{F} = q_{\text{eff}}(\mathbf{v}\times\mathbf{B})`$ ， $`V = 0`$ （力始终垂直于速度，不做功，严格保持动能）。
4. **Vortex**（`vortex`）：绕过中心 $`\mathbf{c}`$ 的 $`Z`$ 轴旋转，令 $`\mathbf{d}_{xy} = (x - c_x, y - c_y, 0)`$ 且 $`\rho = \sqrt{\max(\|\mathbf{d}_{xy}\|^2, 1)}`$ ：

```math
\mathbf{F}_{\text{vortex}} = s_{\text{tang}}\frac{(-d_y, d_x, 0)}{\rho} - s_{\text{inward}}\frac{\mathbf{d}_{xy}}{\rho}
```

5. **Harmonic Trap**（`harmonic_trap`）： $`\mathbf{F} = -k(\mathbf{x} - \mathbf{c})`$ ， $`V = \frac{1}{2}k\|\mathbf{x} - \mathbf{c}\|^2`$ （2D 模式下 $`z`$ 分量置零）。

### 5. 积分器与控温器

全部物理量采用约化 MD 单位（ $`k_B = 1`$ ）。为保持与 `0ffz/particle-hive` 完全一致，`targetVelocity` 表示目标均方速度 $`v_{\text{target}}^2 = \langle v^2 \rangle = d \cdot k_B T`$ （ $`d \in \{2, 3\}`$ ）。

- **`VelocityVerlet`**：辛对称两半步踢 + 漂移（NVE 漂移 `< 1%`）。
- **`Langevin` (BAOAB)**：按 $`\text{B}(\Delta t/2) \to \text{A}(\Delta t/2) \to \text{O} \to \text{A}(\Delta t/2) \to \text{B}(\Delta t/2)`$ 分裂，其中 O 步执行精确 Ornstein–Uhlenbeck 随机更新：

```math
c_1 = e^{-\gamma \Delta t}, \qquad \mathbf{v} \leftarrow c_1\mathbf{v} + \sqrt{(1 - c_1^2)\frac{k_B T}{m}}\,\boldsymbol{\eta}, \qquad \boldsymbol{\eta} \sim \mathcal{N}(0, I_d)
```

- **`Minimize`**：最速下降能量最小化 $`\Delta\mathbf{x} = \operatorname{clip}\left(\frac{\Delta t}{m}\mathbf{F},\, v_{\max}\Delta t\right)`$ ， $`\mathbf{v} = \mathbf{0}`$ 。
- **控温器**（在 `VelocityVerlet` 下生效）：
  - **Berendsen**：

```math
\lambda = \sqrt{\max\left(1 + \Delta t \cdot s_{\text{couple}}\left(\frac{v_{\text{target}}^2}{\max(\langle v^2 \rangle, 0.1)} - 1\right),\, 0.01\right)}, \qquad \mathbf{v} \leftarrow \lambda\mathbf{v}
```

  - **Nose–Hoover**：

```math
Q = \max\left(d N \max(k_B T, 0.05)\cdot 10,\, 1\right), \qquad \dot{\xi} = \frac{2K - d N k_B T}{Q}, \qquad \xi \leftarrow \operatorname{clamp}(\xi + \Delta t\,\dot{\xi}, -10, 10)
```

```math
\mathbf{v} \leftarrow \exp\left(\operatorname{clamp}(-\xi\Delta t, -0.5, 0.5)\right)\mathbf{v}
```

  - **Langevin**：在 Verlet 步末施加 OU 速度控温更新。

### 6. 统计物理与结构分析

- **热力学与维里压强**（[thermo.rs](crates/hive-analytics/src/thermo.rs)）：

```math
K = \frac{1}{2}\sum_{i=1}^N m_i \|\mathbf{v}_i\|^2, \qquad T = \frac{2K}{d N}, \qquad P = \frac{2K + W}{d V}
```

- **麦克斯韦–玻尔兹曼速率分布**（[velocity.rs](crates/hive-analytics/src/velocity.rs)）：对质量为 $`m_s`$ 的物种（ $`T_{\text{eff}} = T / m_s`$ ）：

```math
f_{\text{2D}}(v) = \frac{v}{T_{\text{eff}}} \exp\left(-\frac{v^2}{2 T_{\text{eff}}}\right), \qquad f_{\text{3D}}(v) = \sqrt{\frac{2}{\pi}}\frac{v^2}{T_{\text{eff}}^{3/2}} \exp\left(-\frac{v^2}{2 T_{\text{eff}}}\right)
```

- **径向分布函数 $`g(r)`$**（[rdf.rs](crates/hive-analytics/src/rdf.rs)）：基于 MIC 空间网格直方图，按精确 2D 圆环 $`2\pi r_{\text{mid}}\Delta r`$ 或 3D 球壳 $`\frac{4}{3}\pi(r_{\text{hi}}^3 - r_{\text{lo}}^3)`$ 体积归一化（当 $`N \gt 8,000`$ 时均匀采样 `8,000` 个参考中心）。
- **均方位移与扩散系数**（[msd.rs](crates/hive-analytics/src/msd.rs)）：按持久 `orig_id` 追踪连续未包裹位移：

```math
\operatorname{MSD}(t) = \frac{1}{N}\sum_{i=1}^N \|\mathbf{x}_i^{\text{unwrapped}}(t) - \mathbf{x}_i^{\text{unwrapped}}(t_0)\|^2, \qquad D = \frac{\operatorname{MSD}(t)}{2 d (t - t_0)}
```

- **取向序参量**（[order.rs](crates/hive-analytics/src/order.rs)）：自动估算第一配位壳截断半径 $`r_c = 1.30 \cdot \operatorname{median}(d_{\min})`$ ：

```math
\psi_m(i) = \left|\frac{1}{N_b(i)}\sum_{j \in \mathcal{N}(i)} e^{i m \theta_{ij}}\right| \;(m \in \{4,6\}), \qquad q_l(i) = \sqrt{\frac{4\pi}{2l+1}\sum_{m=-l}^{l}\left|\frac{1}{N_b(i)}\sum_{j \in \mathcal{N}(i)} Y_{lm}(\hat{\mathbf{r}}_{ij})\right|^2} \;(l \in \{4,6\})
```

- **考虑相关性的误差棒**（[stats.rs](crates/hive-analytics/src/stats.rs)）：相邻 MD 样本彼此相关，$`\sigma/\sqrt{n}`$ 会严重低估误差。各量均值的标准误差采用 Flyvbjerg–Petersen 块平均（逐级两两平均直至估计进入平台），同时给出统计低效度 $`g = (\mathrm{SEM}/\mathrm{SEM}_{\text{naive}})^2`$（约多少个样本相当于一个独立样本）。最小二乘漂移若超过其标准误差 $`\mathrm{SEM}\sqrt{12}/\Delta t`$ 的 3 倍即被标出——提示体系尚未平衡。历史的前一段（默认 20%）作为平衡期舍弃。
- **由涨落求热容**：正则系综（Langevin、Nosé–Hoover）用总能涨落，微正则用 Lebowitz–Percus–Verlet 动能涨落公式；Berendsen 与退火运行会标注“非正则”：

```math
\frac{C_V}{N k_B}\Big|_{NVT} = \frac{\langle \delta E^2 \rangle}{N k_B^2 T^2}, \qquad \frac{C_V}{N k_B}\Big|_{NVE} = \frac{d/2}{1 - \dfrac{2\langle \delta K^2 \rangle}{d N k_B^2 T^2}}
```

- **由 MSD 斜率求扩散系数**：在长时间线性段拟合 $`\operatorname{MSD} = 2dDt`$（跳过弹道段），给出 $`R^2`$ 与反常指数 $`\alpha`$（$`\operatorname{MSD} \propto t^\alpha`$：≈2 弹道、1 扩散、<1 笼蔽）。
- **配位壳、配位数与结构因子**：$`g(r)`$ 的第一峰与第一谷、配位数 $`n_c = 4\pi\rho\int_0^{r_{\min}} g(r) r^2\,dr`$（2D 为 $`2\pi\rho\int g\,r\,dr`$），以及由 $`g(r)`$ 经 Lorch 窗傅里叶变换得到的 $`S(q)`$ 和主峰 $`q^*`$（Hansen–Verlet 判据：3D 结晶时 $`S(q^*) \gtrsim 2.8`$）：

```math
S_{\text{3D}}(q) = 1 + 4\pi\rho\int_0^{R} r^2\,[g(r)-1]\,\frac{\sin qr}{qr}\,w(r)\,dr, \qquad S_{\text{2D}}(q) = 1 + 2\pi\rho\int_0^{R} r\,[g(r)-1]\,J_0(qr)\,w(r)\,dr
```

- **密度剖面**：沿 $`x`$ / $`y`$ / $`z`$ 分层统计各物种数密度，并给出分离度（0 为均匀混合，1 为完全分相）。全局 $`\psi_6`$ / $`q_6`$ 随时间的曲线可一眼看出退火中的结晶过程。以上结果均写入汇总 JSON 的 `statistics` 字段。
- **通用 DBSCAN 聚类**（[clustering.rs](crates/hive-analytics/src/clustering.rs)）：MIC 空间网格加速的 DBSCAN，支持 `species_filter: None`（全物种）或指定物种，返回按簇大小降序编号（`0` 为最大簇，`-1` 为噪声）以及簇尺寸直方图。

---

## 从源码构建

### 环境要求
- **Rust 工具链**：**Rust 1.95+**（由 `eframe`/`egui 0.38` 与 `egui_plot 0.39` 依赖要求；已在 `rustc 1.99.1` 验证通过），需包含 `rustfmt` 与 `clippy`。
- **GPU**：支持 Vulkan、DirectX 12 或 Metal 的显卡（用于 `hive-gpu` 与图形界面；`hive-core` 与 `hive-analytics` 亦可在无 GPU 环境中独立编译与运行）。
- **Linux 桌面编译依赖（Ubuntu / Debian）**：
  ```bash
  sudo apt-get update && sudo apt-get install -y --no-install-recommends \
    pkg-config libfontconfig1-dev libwayland-dev libxkbcommon-dev \
    libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
  ```

### 编译与测试

```bash
git clone https://github.com/FelixJiashengFu/particle-hive-rs.git
cd particle-hive-rs

# 编译发行版二进制文件
cargo build --release -p hive-app

# 运行全工作区测试（hive-gpu 集成测试需要 GPU 适配器；Mesa lavapipe 亦可：
# sudo apt-get install mesa-vulkan-drivers）
cargo test --workspace

# 无需 GPU、CI 在 Linux/Windows/macOS 均运行的检查：WGSL 着色器校验与全部 hive-gpu CPU 单元测试
cargo test -p hive-gpu --test wgsl_validation
cargo test -p hive-gpu --lib

# GPU 集成测试套件（CI 在 Ubuntu 24.04 上通过 Mesa lavapipe 运行）
cargo test -p hive-gpu --test gpu_parity_and_render --test glass_compositor --test prefix_sum
```

---

## CLI 与 GUI 使用指南

### 1. 交互式科学工作室 (GUI)

```bash
# 默认启动（打开 01_morse_liquids 预设）
./target/release/particle-hive-rs

# 启动时直接加载指定预设或外部 YAML 文件
./target/release/particle-hive-rs gui --preset water_hexagonal_ice
./target/release/particle-hive-rs path/to/config.yml

# 指定界面语言（默认根据系统语言自动选择）
./target/release/particle-hive-rs gui --preset water_hexagonal_ice --lang zh
./target/release/particle-hive-rs gui --preset water_hexagonal_ice --lang en

# 自动化截图并优雅退出（用于无人工值守 / QA 验收）
./target/release/particle-hive-rs gui --preset water_hexagonal_ice --exit-after-frames 20 --screenshot studio.png

# 忽略（并保留）之前会话保存的界面偏好
./target/release/particle-hive-rs gui --fresh

# 指定主题与面板布局启动（`particle-hive-rs themes` 列出 30 款主题）
./target/release/particle-hive-rs gui --theme rice_paper --layout bottom-drawer
```

**快捷键与视口交互**（在工作室中按 `F1` 即可查看）：
- `Space` 运行 / 暂停 · `.` 单步 · `R` 重置 · `Esc` 取消选中或关闭浮层。
- `1`–`8` 切换工具（`1` Orbit、`2` Inspect、`3` Attract、`4` Repel、`5` Vortex、`6` Heat、`7` Freeze、`8` Spawn），也可在玻璃工具栏上点选。
- `Ctrl/⌘ K` 命令面板——中英文模糊搜索预设、工具、着色模式与各项操作。
- `F` 将相机取景到面板之间的空白区域 · `A` 自动旋转（转台） · `G` 相机跟随选中粒子 · `[` / `]` 隐藏或显示工作台 / 检视器 · `T` 切换浅色 / 深色面板。
- `Ctrl/⌘ O` 打开 YAML · `Ctrl/⌘ S` 保存 YAML · `Ctrl/⌘ Shift S` 保存含玻璃界面的整窗截图。
- **3D 视口**：左键拖拽旋转，右键/中键平移，滚轮缩放；画刷工具下滚轮调节画刷半径、右键旋转视角。相机预设视角平滑过渡。
- **面板**可停靠到任意边缘或悬浮：拖动顶端把手（双击在悬浮与停靠间切换，右键弹出菜单），拖动同侧两面板间的分隔条，从朝向场景的一边调整大小，把面板甩向边缘即收起、拉动边缘小标签即展开。顶栏 ▦ 按钮提供预设布局与工具栏位置。布局、主题、颜色与玻璃设置在会话之间自动保存（`--fresh` 忽略）。
- **主题**：顶栏 ◐ 按钮打开“外观”页——30 款主题色卡（可按分组筛选）、8 种强调色、浅色 / 深色面板、纹理与柔光强度、可自定义三段渐变与 13 种图案的背景，以及玻璃参数。
- **录制**：点击 Dock 中的 ● 按钮，将场景 PNG 帧序列写入所选文件夹；可用 `ffmpeg -framerate 30 -i frame_%05d.png -vf "pad=ceil(iw/2)*2:ceil(ih/2)*2" -pix_fmt yuv420p out.mp4` 合成视频。
- **拖拽热加载**：将任意 `.yml` / `.yaml` 文件拖入窗口即可立即加载。
- **界面语言**：点击 **`中文 / EN`** 按钮实时切换全部卡片、曲线与标签，窗口标题同步切换。

### 2. 无头命令行模式 (CLI)

```bash
# 列出全部 10 个内置预设
particle-hive-rs presets

# 校验 YAML 配置文件（兼容 0ffz/particle-hive 配置、UTF-8 BOM 与中文注释）
particle-hive-rs validate presets/*.yml custom.yml

# 无头运行并导出 Extended XYZ (OVITO)、热力学 CSV、汇总 JSON 与最终 PNG
particle-hive-rs run presets/03_water_hexagonal_ice.yml \
  --steps 1500 --backend gpu --seed 42 \
  --out-xyz water.xyz --xyz-every 100 \
  --out-csv thermo.csv --out-json summary.json \
  --render-png water.png --width 1440 --height 900

# 渲染高分辨率 PNG（支持自定义着色模式与科学色表）
particle-hive-rs render --preset 07_ionic_nacl_crystal \
  --steps 1500 --bonds --color-mode type --colormap inferno \
  --width 1440 --height 900 --out nacl.png

# 以任一主题的背景渲染
particle-hive-rs render --preset 07_ionic_nacl_crystal --steps 1500 --theme starry_sky --out nacl_stars.png

# 列出 30 款主题
particle-hive-rs themes

# 运行 GPU vs CPU 性能基准测试
particle-hive-rs bench --counts 1000,10000,50000,100000 --steps 300 --backend gpu
particle-hive-rs bench --counts 1000,10000 --steps 100 --backend cpu
```

---

## 10 个内置科学预设

| ID | 维度 | 默认 $`N`$ | 物理机制与亮点 |
| --- | :---: | ---: | --- |
| `01_morse_liquids` | 2D | 2,048 | 配体–单体双组分 Morse 液体混合 + `!param` 实时滑块 + 成键渲染 |
| `02_ab_dimers` | 2D | 512 | 短程强 A–B Morse 成键 + 宽程同种位阻屏蔽，形成离散 A–B 二聚体 |
| `03_water_hexagonal_ice` | 3D | 500 | 5-位点 TIP5P 水分子（`O + H1/H2 + 隐藏孤对 L1/L2`）退火成六方冰 Ice Ih |
| `04_rocksalt_striped` | 2D | 512 | Pretti et al. (2019) 流体 → 正方岩盐 → 条纹六方晶格相变 |
| `05_tersoff_covalent` | 2D | 800 | 键序简化 Tersoff 共价网络，支持 $`\beta, n, A, B`$ 实时调参 |
| `06_stillinger_weber_3d` | 3D | 512 | 真三体角势 Stillinger–Weber 驱动 3D 四面体网络自组装 |
| `07_ionic_nacl_crystal` | 3D | 512 | Na⁺/Cl⁻ 离子 WCA 硬核 + 屏蔽 Yukawa 静电结晶 + 发光键 |
| `08_gravity_sedimentation` | 2D | 1,500 | 软墙盒子内重/轻双物种在向下重力下的沉降分层 (`BAOAB`) |
| `09_catalytic_reaction` | 2D | 900 | 临近催化反应 `A + C → B + C` 与自发 `B → A` 再生循环 |
| `10_benchmark_100k` | 2D | 100,000 | 10 万粒子氩 Morse 流体 GPU 空间哈希高吞吐基准 |

---

## YAML 配置指南（`!param`、退火、反应与成键）

`particle-hive-rs` 原生兼容全部 `0ffz/particle-hive` YAML 配置（同时支持 `interactions -> force -> pair` 与 `interactions -> pair -> force` 两种嵌套写法、`coulomb` 别名、十六进制颜色以及 UTF-8 BOM / 中文注释），并扩展支持多阶段退火、双分子反应与动态成键规则：

```yaml
# 支持 UTF-8 BOM 与中文注释 / Supports UTF-8 BOM & multilingual comments
name: "自定义反应晶体 (Custom Reactive Crystal)"
simulation:
  count: 512
  minGridSize: 10.0
  dT: 0.0025
  conversionRate: 50
  maxVelocity: 10.0
  maxForce: 5000.0
  targetVelocity: !param;min=0.5;max=14.0 4.2   # 自动在 Live Params 中生成滑块
  targetVelocityStrength: 3.0
  threeDimensions: false
  boundary: periodic         # periodic | softWall | reflect
  integrator: velocityVerlet # velocityVerlet | langevin | minimize
  thermostat: berendsen      # none | berendsen | langevin | noseHoover
  size: { width: 80, height: 80, depth: 80 }

particles:
  A: { color: "ff4444", radius: 1.3, distribution: 1, mass: 1.0, charge: 1.0 }
  B:
    color: "4499ff"
    radius: 1.3
    distribution: 1
    convertTo: { type: A, chance: 0.01 }

interactions:
  morse:
    A-B: { De: !param;min=1.0;max=30.0 10.0, a: 8.0, re: 2.65 }
  gravity:
    global: { fx: 0.0, fy: -0.05, fz: 0.0 }

annealing:
  - name: "降温结晶 / Cool to Ordered Phase"
    duration_steps: 650
    start_target_v2: 8.0
    end_target_v2: 2.6
    strength: 3.5

reactions:
  - reactants: ["A", "A"]
    products: ["A", "B"]
    cutoff: 3.2
    probability: 0.5
    energy_barrier: 0.0

bond_rules:
  - pair: "A-B"
    cutoff: 3.05
    style: solid             # solid | dashed | glow
    color: "#94a3b8"
    radius: 0.22
```

---

## v0.3.0 更新说明

**液态玻璃界面。** `hive-gpu` 新增 `GlassCompositor`（`glass.rs`、`shaders/glass.wgsl`、`shaders/glass_downsample.wgsl`）：先把场景复制进 8 级 mip 链，再在 `egui_wgpu` 绘制回调中以一次实例化绘制画出本帧全部玻璃（最多 32 个圆角矩形），位于所有 egui 图层之下。着色流程沿用 Liquid Glass UI 的 `engine.ts`：圆角矩形 SDF、斜面高度场与法线、边缘弯折与 RGB 色散、中心放大、32 采样黄金角磨砂、顶部反射、三层内阴影、棚拍式边缘光与菲涅尔、暖色焦散、边缘描线、边缘映射周围画面、双层投影与按压高光。文字与控件仍由 egui 绘制在玻璃之上，保持清晰。弹簧参数取自该组件库（`slide` ω 14 ζ 0.75，`hoverX` ω 17 ζ 0.42）。

**新功能。** 命令面板（`Ctrl/⌘ K`）· 快捷键一览（`F1`）· 玻璃通知取代状态胶囊 · 透镜标签页与玻璃工具栏（附画刷浮层）· 带“跟随”按钮的粒子检视卡片 · 相机自动旋转（`A`）、跟随粒子（`G`），预设视角平滑过渡并自动取景到空白区域 · 实时色标图例（“物种类型”模式下列出物种，其余模式显示真实数据范围）及“锁定色标范围” · 可编辑颜色的渐变场景背景（亦可 `render --backdrop gradient`）· PNG 帧序列录制 · 状态栏 NVE 能量漂移读数 · 可调宽侧栏卡片 · 界面偏好跨会话保存（`--fresh` 忽略）· 玻璃设置：磨砂、着色浓度、折射、边缘映射、磨砂采样数、降低透明度、减弱动态效果 · 新快捷键 `Ctrl/⌘ O`、`Ctrl/⌘ S`、`Ctrl/⌘ Shift S`、`F`、`[`、`]`。

**主题、停靠与统计。** `hive-gpu` 的背景通道新增 `SceneBackground::Styled`：三段渐变、柔光与 13 种程序化图案（网格、亚麻、纸纹、大理石、木纹、水磨石、炭笔、星空、烛光、雨痕、薄雾、落日、留白），并加抖动去色带。`hive-app` 新增 30 款主题（`ui/themes.rs`）及运行时读取的浅色 / 深色调色板、随主题着色的玻璃材质、外观页（`ui/appearance_tab.rs`）、停靠几何与交互（`ui/panels.rs`：四边停靠或悬浮、同侧分屏、边缘调整、落点预览、甩动收起、边缘标签、预设布局），以及空闲区域之间的相机重取景（`Camera3D::reframe_region`）。`hive-analytics` 新增 `stats.rs`：块平均标准误差、漂移检验、热容、MSD 拟合与反常指数、`g(r)` 配位壳与配位数、`S(q)`、密度剖面与分离度。分析页新增统计摘要卡片（可复制为 Markdown 表格）、拟合线与配位壳标记、`S(q)`、密度剖面、$`\psi_6`$/$`q_6`$ 时间曲线与快速跳转标签。命令行：`gui --theme / --layout`、`render --theme`、`themes`。

**问题修复。**
- *Linux 安装包需要 glibc 2.43*（由最新的构建机编译），在 Ubuntu 24.04 LTS 等当前主流发行版上无法启动；现改在 Ubuntu 24.04 上编译（glibc ≥ 2.39），发布工作流会自动检查这一要求。
- *`--fresh` 并不“干净”：* 即使加了 `--fresh`，eframe 仍会恢复 egui 自身保存的记忆（滚动位置、弹出层），自动化运行还会覆盖它；现在全新与自动化会话既不读取也不写入。
- *导出的场景 PNG 与录制帧偏离中心：* 相机取景在面板留出的空白区域内，而没有面板的图片并不需要这样；导出时现在会重新居中。
- *短历史中启动瞬变仍压扁热力学曲线*（瞬变样本超过 2% 时）；稳健纵轴现在在前 1/4 样本远离其余样本时将其忽略。
- *GPU 回读失败会直接崩溃*（例如设备丢失后）；现在记录日志，生成粒子时若扩容回读失败则跳过，而不是丢失全部粒子。
- *初始重叠：* 初始化器的防重叠检查只用了新粒子自身的半径，小粒子可能生成在先前放置的大粒子内部；现改用两者中较大的半径（回归测试 `hive-core/tests/init_overlap.rs`）。因此相同随机种子得到的初始构型与 v0.2 不同。
- *逐帧 GPU 阻塞：* 选中粒子后，渲染器为画选中圆环每帧回读整个粒子缓冲；现在光环由球体着色器在 GPU 上直接绘制，轨迹快照仅在步数变化时回读，检视卡片以 20 Hz 轮询而非每帧回读。
- *热力学曲线被首个样本压扁：* `03_water_hexagonal_ice` 等预设的随机初始构型势能约为 10²⁰，导致之后的曲线全被压平；现在纵轴忽略此类启动尖峰（可关闭）。
- *检视卡片序参量：* 之前按快照下标查询旧快照上计算的序参量，生成新粒子后会错位；现改为按 `orig_id` 查询。
- *色标图例：* 之前始终显示 `min (0.0) / max (1.0)`；现显示实时数据范围（“物种类型”模式下显示物种列表）。
- *重置：* 重置时同步刷新速率直方图与序参量，暂停状态下重置不再显示过期分布。
- *空格键：* 按钮获得键盘焦点时不再重复切换播放状态。
- CI 新增无需 GPU 的着色器校验（naga）与玻璃/相机单元测试。

---

## 开源许可与致敬

- 本项目基于 **MIT License** 开源，详见 [LICENSE](LICENSE)（Copyright © 2026 FelixJiashengFu）。
- 液态玻璃着色移植自 Bilal Abdullah Gürşen 的 [Liquid Glass UI](https://github.com/bilalgursen/liquid-glass)（MIT，[文档](https://liquidglass.onemorethink.dev/docs)），详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
- 致敬 [0ffz/particle-hive](https://github.com/0ffz/particle-hive) 开创性的 YAML 驱动力场沙盒架构与丰富物理场景生态；本项目在保持 YAML 完全兼容的基础上，使用纯 Rust、`wgpu 30`、`egui 0.38` 与多级 WGSL 计算管线对其物理引擎、真三体相互作用、3D 光线追踪渲染及科研统计分析进行了全面重构与拓展。
