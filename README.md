# particle-hive-rs

**基于 Rust (`wgpu 30` + `egui 0.38`) 的新一代 GPU 加速力场与分子动力学交互式仿真平台**  
**Next-generation GPU-accelerated force-field & molecular dynamics simulator in Rust (`wgpu 30` + `egui 0.38`)**

[![CI](https://github.com/FelixJiashengFu/particle-hive-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/FelixJiashengFu/particle-hive-rs/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

> 📐 **深度架构与着色器管线说明 / Deep-Dive Architecture:** [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)  
> 🙏 **致敬 / Inspiration:** 受 [0ffz/particle-hive](https://github.com/0ffz/particle-hive) 启发并在其基础上以 Rust + WGSL 全面重构与扩展，**100% 向后兼容**原有 YAML 配置文件。

---

## 展示画廊 / Visual & Physics Gallery

### Pro Scientific Studio 实时交互界面 / Live GPU Studio (`03_water_hexagonal_ice`)

![particle-hive-rs Pro Scientific Studio](docs/assets/studio_gui.png)

*上图：在 NVIDIA GeForce RTX 2080 上运行 5-位点 TIP5P 3D 水分子退火仿真，展示暗色科研工作台、实时 3D 光线追踪球体、实线共价 O–H 键与虚线氢键、预设卡片以及可调节的染色/光学面板。*  
*Above: Live 5-site TIP5P 3D water annealing inside the dark scientific studio on an NVIDIA GeForce RTX 2080, showing analytic ray-cast spheres, solid covalent O–H bonds, dashed hydrogen bonds, preset cards, and live visual controls.*

### 自组装与相变高清渲染 / High-Resolution Physics Renders (`1440×900`, RTX 2080)

| A–B 选择性二聚体 (2D, `800 steps`) | TIP5P 3D 六方冰 Ice Ih (`1500 steps`) |
| :---: | :---: |
| ![A-B Dimers](docs/assets/ab_dimers.png) | ![Water Hexagonal Ice](docs/assets/water_ice.png) |
| 强短程 A–B 莫尔斯成键 + 宽程同种空间位阻屏蔽，自发形成离散 A–B 双原子分子 (`02_ab_dimers.yml`) | 5-位点水分子（O + H1/H2 + 隐藏孤对电子 L1/L2）退火组装为四面体氢键网络 (`03_water_hexagonal_ice.yml`) |

| 胶体岩石盐 $\to$ 条纹六方相变 (2D, `1500 steps`) | NaCl 离子晶体自组装 (3D, `1500 steps`) |
| :---: | :---: |
| ![Rocksalt to Striped](docs/assets/rocksalt_striped.png) | ![Ionic NaCl Crystal](docs/assets/ionic_nacl.png) |
| 复现 Pretti 等人 (Science Advances 2019)：高温流体 $\to$ 正方岩盐棋盘格 $\to$ 条纹六方晶格相变 (`04_rocksalt_striped.yml`) | $\text{Na}^+$/$\text{Cl}^-$ WCA 硬核 + 屏蔽 Yukawa 静电相互作用在周期盒中自发结晶 (`07_ionic_nacl_crystal.yml`) |

---

## 与 `0ffz/particle-hive` 的能力对比 / Capability Comparison vs `0ffz/particle-hive`

| 维度 / Dimension | `0ffz/particle-hive` | `particle-hive-rs` (本项目 / This Repo) |
| --- | --- | --- |
| **技术栈 / Stack** | TypeScript + 浏览器 WebGPU | **纯 Rust (`wgpu 30` + `eframe`/`egui 0.38` + `egui_plot 0.39`)**，原生窗口 + 无头 CLI |
| **物理双引擎 / Backends** | 仅浏览器 GPU | **GPU (WGSL) + 多核 CPU 参考引擎 (Rayon `CpuSimulation`)**，严格交叉验证 |
| **两体势能 / Pairwise Potentials** | 基础 LJ / Morse / 简化 Tersoff 等 | **9 种完整两体势**：LJ, Morse, TersoffSimple, Yukawa/Coulomb, WCA, Buckingham (含短距软核保护), Harmonic, Mie $(n,m)$, Gaussian |
| **多体角势 / 3-Body Potential** | 无真三体角势 | **真三体 Stillinger–Weber**（精确解析梯度，零原子锁 32 邻缓存） |
| **个体外力 / External Forces** | 基础重力/常量力 | **5 种外力**：Gravity, ElectricField, MagneticField (Lorentz), Vortex, HarmonicTrap |
| **边界条件 / Boundaries** | 软墙 / 基础盒约束 | **Periodic (MIC 周期边界 + 连续未包裹坐标)**, **SoftWall (WCA)**, **Reflect (镜面反射)** |
| **积分器与控温 / Integrators & Thermostats** | Velocity Verlet + 速度标定 | **VelocityVerlet / Langevin (BAOAB) / Minimize**；**None (NVE) / Berendsen / Langevin / Nose-Hoover** + 多阶段温度退火 |
| **化学反应 / Reactions** | 单物种随机 `convertTo` | **`convertTo` + 临近双分子反应 $A + B \to C + D$**（双端原子 CAS 抢占，支持能量势垒） |
| **空间哈希与归约 / Grid & Reduction** | CPU 参与或单帧回传统计（issue #11） | **全 GPU 3 级 Blelloch 前缀和**（支持 $\le 262,144$ 单元，零 CPU 回传）+ **GPU 树形归约** (`16 B` 输出) |
| **小体系安全 / Small-$N$ Safety** | $< 64$ 粒子易越界（issue #8） | 全部计算着色器入口严格拦截 `id >= particle_count`，**$N \in \{0, 1, 2, 7, 31\}$ 零崩溃、零 NaN** |
| **3D 渲染 / 3D Rendering** | 2D / 基础 3D 绘制 | **视角空间解析光线球替身 (`frag_depth`)** + Blinn-Phong/Fresnel/AO/雾化 + **12 棱柱间接绘制键**（Solid / Dashed / Glow） |
| **着色与科学色表 / Color & Maps** | 基础类型着色 | **7 种着色模式**（Type, Speed, Force, PotentialEnergy, Neighbors, Cluster, OrderParam）$\times$ **6 种科学色表**（Inferno, Viridis, Plasma, Magma, Turbo, Coolwarm） |
| **统计物理与聚类 / Analytics** | 预设 `"monomer"` 易崩溃 | 实时 $E_k, E_p, E_{\text{tot}}, T, \langle v^2 \rangle, P$；速率直方图 + 2D/3D Maxwell-Boltzmann；MIC $g(r)$；MSD & $D$；**2D $\psi_4, \psi_6$ & 3D $q_4, q_6$**；**通用任意物种空间网格 DBSCAN** |
| **配置与导出 / Config & Export** | YAML 加载（部分特性受限） | **100% 兼容 `0ffz/particle-hive` YAML** + `!param` 滑块提取 + 实时编辑热重载 + **Extended XYZ / CSV / JSON / 1080p PNG** |

---

## 实测性能基准 / Measured Benchmarks (NVIDIA GeForce RTX 2080 vs Rayon CPU)

以下数据全部来自发行版二进制 `target\release\particle-hive-rs.exe bench` 在测试机上的真实计时输出（测试预设：`10_benchmark_100k`，2D Morse 氩流体，保持粒子数密度恒定按 $\sqrt{N}$ 缩放盒子；GPU 为 **NVIDIA GeForce RTX 2080**，CPU 为 **AMD Ryzen 9 9950X3D 16-Core / 32-Thread** + Rayon 并行）：

> Measured directly with `target\release\particle-hive-rs.exe bench` using `10_benchmark_100k` (constant-density 2D Morse argon) on **NVIDIA GeForce RTX 2080** vs **AMD Ryzen 9 9950X3D (16C / 32T, Rayon)**:

| 粒子数 $N$ | 后端 / Backend | 步数 / Steps | 总耗时 / Wall (ms) | 单步耗时 / ms/step | 吞吐量 / M particle-steps/s | 相对 10K CPU 加速比 |
| ---: | :---: | ---: | ---: | ---: | ---: | :---: |
| `1,000` | GPU (RTX 2080) | 300 | `73.70` | `0.2457` | `4.07` | — |
| `1,000` | CPU (Rayon 32T) | 100 | `23.73` | `0.2373` | `4.21` | `1.00×` (小体系调度主导) |
| `10,000` | GPU (RTX 2080) | 300 | `83.53` | `0.2784` | `35.91` | **`5.30×` vs CPU** |
| `10,000` | CPU (Rayon 32T) | 100 | `147.50` | `1.4750` | `6.78` | `1.00×` |
| `50,000` | GPU (RTX 2080) | 300 | `245.24` | `0.8175` | `61.17` | — |
| `100,000` | GPU (RTX 2080) | 300 | `422.45` | `1.4082` | **`71.01`** | — |

---

## 数学模型与物理方程 / Mathematical Formulation

以下全部公式均直接对照 [potentials.rs](crates/hive-core/src/potentials.rs)、[cpu_sim.rs](crates/hive-core/src/cpu_sim.rs)、[forces_and_step.wgsl](crates/hive-gpu/src/shaders/forces_and_step.wgsl)、[verlet_half.wgsl](crates/hive-gpu/src/shaders/verlet_half.wgsl)、[reduce_stats.wgsl](crates/hive-gpu/src/shaders/reduce_stats.wgsl) 及 [crates/hive-analytics/src](crates/hive-analytics/src) 中的实际实现核实。

### 1. 符号与最小镜像约定 / Sign & Minimum Image Convention

设粒子 $i$ 与 $j$ 的分离向量为 $\mathbf{r}_{ij} = \mathbf{x}_i - \mathbf{x}_j$；当边界为 `Periodic` 时施加最小镜像约定（MIC）：

$$\Delta x_\alpha \leftarrow \Delta x_\alpha - L_\alpha \operatorname{round}\!\left(\frac{\Delta x_\alpha}{L_\alpha}\right), \qquad r = \|\mathbf{r}_{ij}\|, \qquad \hat{\mathbf{r}}_{ij} = \frac{\mathbf{r}_{ij}}{r}$$

所有两体标量力采用正值表示**排斥**、负值表示**吸引**：

$$F(r) = -\frac{\mathrm{d}V(r)}{\mathrm{d}r}, \qquad \mathbf{F}_{ij} = F(r)\,\hat{\mathbf{r}}_{ij}, \qquad U_i \mathrel{+}= \frac{1}{2}V(r), \qquad W_i \mathrel{+}= \frac{1}{2}r F(r)$$

### 2. 九种两体势能 / All 9 Pairwise Potentials

1. **Lennard-Jones (12-6)**（`lennardJones`）：

   $$V_{\text{LJ}}(r) = 4\varepsilon\left[\left(\frac{\sigma}{r}\right)^{12} - \left(\frac{\sigma}{r}\right)^6\right], \qquad F_{\text{LJ}}(r) = \frac{24\varepsilon}{r}\left[2\left(\frac{\sigma}{r}\right)^{12} - \left(\frac{\sigma}{r}\right)^6\right]$$

   *(代码安全下限 $r \ge 10^{-4}$；WGSL 计算中另对 $\sigma/r \le 20$ 做上界保护以避免单精度溢出。)*

2. **Morse**（`morse`，以 $-D_e$ 平移使 $V(\infty) = 0$）：

   $$V_{\text{Morse}}(r) = D_e\left[\left(1 - e^{-a(r - r_e)}\right)^2 - 1\right], \qquad F_{\text{Morse}}(r) = -2 a D_e e^{-a(r - r_e)}\left(1 - e^{-a(r - r_e)}\right)$$

3. **Simplified Bond-Order Tersoff**（`tersoff_simple`）：  
   平滑截断函数 $f_c(r)$（参数 `cutoffR` $= R$，`cutoffD` $= D$）：

   $$f_c(r) = \begin{cases} 1, & r \le R - D \\ \dfrac{1}{2} - \dfrac{1}{2}\sin\!\left(\dfrac{\pi}{2}\dfrac{r - R}{D}\right), & R - D < r < R + D \\ 0, & r \ge R + D \end{cases}$$

   局部配位数 $z_i = \sum_{j \ne i} f_c(r_{ij})$ 与键序系数 $b_{ij}(z_i) = \left(1 + (\beta z_i)^n\right)^{-1/(2n)}$：

   $$V_{\text{Tersoff}}(r, z_i) = f_c(r)\left(A e^{-\lambda_1 r} - b_{ij}(z_i) B e^{-\lambda_2 r}\right), \qquad F_{\text{Tersoff}}(r, z_i) = -\left.\frac{\partial V_{\text{Tersoff}}}{\partial r}\right|_{z_i}$$

   *(注：与 `0ffz/particle-hive` 一致，力计算在固定局部配位数 $z_i$ 下对 $r$ 求偏导。)*

4. **Screened Coulomb / Yukawa**（`yukawa` / `coulomb`）：  
   若 YAML 使用 `coulomb: { k }` 而未显式指定 `strength`，则自动取 $S = k q_a q_b$、$\kappa = 0$：

   $$V_{\text{Yukawa}}(r) = \begin{cases} S\dfrac{e^{-\kappa r}}{r} - V_{\text{shift}}, & r < r_{\text{cut}} \text{ 或 } r_{\text{cut}} \le 0 \\ 0, & r \ge r_{\text{cut}} > 0 \end{cases}, \qquad F_{\text{Yukawa}}(r) = S\frac{e^{-\kappa r}}{r}\left(\frac{1}{r} + \kappa\right)$$

   其中当 $r_{\text{cut}} > 0$ 时 $V_{\text{shift}} = S e^{-\kappa r_{\text{cut}}} / r_{\text{cut}}$，当 $r_{\text{cut}} \le 0$ 时 $V_{\text{shift}} = 0$。

5. **Weeks–Chandler–Andersen (WCA)**（`wca`）：

   $$r_{\text{cut}} = 2^{1/6}\sigma, \qquad V_{\text{WCA}}(r) = \begin{cases} V_{\text{LJ}}(r) + \varepsilon, & r < r_{\text{cut}} \\ 0, & r \ge r_{\text{cut}} \end{cases}, \qquad F_{\text{WCA}}(r) = \begin{cases} F_{\text{LJ}}(r), & r < r_{\text{cut}} \\ 0, & r \ge r_{\text{cut}} \end{cases}$$

6. **Buckingham (exp-6) 含短距防塌缩软墙**（`buckingham`）：  
   在 $r \ge r_{\min}$ 区域为经典 Buckingham 势：

   $$V_{\text{Buck}}(r) = A e^{-Br} - \frac{C}{r^6}, \qquad F_{\text{Buck}}(r) = A B e^{-Br} - \frac{6C}{r^7}$$

   为防止 $r \to 0$ 时 $-C/r^6 \to -\infty$ 引发的数值塌缩，当 $r_{\min} > 0$ 且 $r < r_{\min}$ 时连续切换为二次排斥墙（$F_0 = \max(F_{\text{Buck}}(r_{\min}), 10)$）：

   $$V_{\text{wall}}(r) = V_{\text{Buck}}(r_{\min}) + F_0(r_{\min} - r) + 250(r_{\min} - r)^2, \qquad F_{\text{wall}}(r) = F_0 + 500(r_{\min} - r)$$

7. **Harmonic Spring**（`harmonic`）：

   $$V_{\text{Harm}}(r) = \frac{1}{2}k(r - r_0)^2, \qquad F_{\text{Harm}}(r) = -k(r - r_0) \qquad (r < r_{\text{cut}} \text{ 或 } r_{\text{cut}} \le 0)$$

8. **Generalized Mie $(n, m)$**（`mie`）：  
   当 $n, m > 0$ 且 $|n - m| \ge 10^{-3}$ 时（否则回退为 $(12, 6)$）：

   $$C(n, m) = \frac{n}{n - m}\left(\frac{n}{m}\right)^{\frac{m}{n - m}}, \qquad V_{\text{Mie}}(r) = C\varepsilon\left[\left(\frac{\sigma}{r}\right)^n - \left(\frac{\sigma}{r}\right)^m\right], \qquad F_{\text{Mie}}(r) = \frac{C\varepsilon}{r}\left[n\left(\frac{\sigma}{r}\right)^n - m\left(\frac{\sigma}{r}\right)^m\right]$$

9. **Gaussian Core / Well**（`gaussian`）：

   $$V_{\text{Gauss}}(r) = A \exp\!\left(-\frac{(r - r_0)^2}{2\sigma^2}\right), \qquad F_{\text{Gauss}}(r) = A \frac{r - r_0}{\sigma^2} \exp\!\left(-\frac{(r - r_0)^2}{2\sigma^2}\right)$$

### 3. 真三体角势 / True 3-Body Stillinger–Weber (`stillinger_weber`)

截断半径为 $r_{\text{cut}} = a\sigma$。在 $r < a\sigma$ 内同时包含两体项 $V_2$ 与顶点 $i$ – 邻臂 $(j, k)$ 三体角项 $V_3$（其中 $\mathbf{u} = \mathbf{x}_j - \mathbf{x}_i$，$\mathbf{v} = \mathbf{x}_k - \mathbf{x}_i$，$\cos\theta_{jik} = \hat{\mathbf{u}}\cdot\hat{\mathbf{v}}$）：

$$V_2(r) = \varepsilon A \left[B\left(\frac{r}{\sigma}\right)^{-p} - \left(\frac{r}{\sigma}\right)^{-q}\right]\exp\!\left(\frac{\sigma}{r - a\sigma}\right)$$

$$V_3(\mathbf{u}, \mathbf{v}) = \varepsilon \lambda \exp\!\left(\frac{\gamma\sigma}{r_{ij} - a\sigma} + \frac{\gamma\sigma}{r_{ik} - a\sigma}\right)\left(\cos\theta_{jik} - \cos\theta_0\right)^2$$

CPU 与 WGSL 均直接计算精确解析梯度 $\mathbf{F}_j = -\nabla_{\mathbf{u}} V_3$、$\mathbf{F}_k = -\nabla_{\mathbf{v}} V_3$ 及 $\mathbf{F}_i = -(\mathbf{F}_j + \mathbf{F}_k)$，严格满足动量守恒与 NVE 能量守恒（维里贡献 $W_3 = \mathbf{u}\cdot\mathbf{F}_j + \mathbf{v}\cdot\mathbf{F}_k$，势能均分为 $V_3/3$）。

### 4. 五种个体外力 / 5 Individual / External Forces

1. **Gravity**（`gravity`）：$\mathbf{F} = m\mathbf{g}$，$V = -m\mathbf{g}\cdot\mathbf{x}$（若仅给标量 `force`，默认沿 $Y$ 轴方向以兼容上游 `ConstantForce`）。
2. **Electric Field**（`electric_field`）：$\mathbf{F} = q_{\text{eff}}\mathbf{E}$，$V = -q_{\text{eff}}\mathbf{E}\cdot\mathbf{x}$，其中 $q_{\text{eff}} = q$（$|q| > 10^{-6}$）否则取 $1$。
3. **Magnetic Field**（`magnetic_field`）：Lorentz 力 $\mathbf{F} = q_{\text{eff}}(\mathbf{v}\times\mathbf{B})$，$V = 0$（不做功，严格保持动能）。
4. **Vortex**（`vortex`）：绕过中心 $\mathbf{c}$ 的 $Z$ 轴旋转，令 $\mathbf{d}_{xy} = (x - c_x, y - c_y, 0)$，$\rho = \sqrt{\max(\|\mathbf{d}_{xy}\|^2, 1)}$：

   $$\mathbf{F}_{\text{vortex}} = s_{\text{tang}}\frac{(-d_y, d_x, 0)}{\rho} - s_{\text{inward}}\frac{\mathbf{d}_{xy}}{\rho}$$

5. **Harmonic Trap**（`harmonic_trap`）：$\mathbf{F} = -k(\mathbf{x} - \mathbf{c})$，$V = \frac{1}{2}k\|\mathbf{x} - \mathbf{c}\|^2$（2D 时 $z$ 分量置零）。

### 5. 积分器与控温器 / Integrators & Thermostats

所有温度/能量采用约化 MD 单位（$k_B = 1$）；在兼容上游 `targetVelocity` 定义下，`targetVelocity` 表示目标均方速度 $v_{\text{target}}^2 = \langle v^2 \rangle = d \cdot k_B T$（$d \in \{2, 3\}$）：

- **`VelocityVerlet`**：标准两半步踢 + 全步漂移，NVE 漂移 $< 1\%$。
- **`Langevin` (BAOAB)**：按 $\text{B}(\frac{\Delta t}{2}) \to \text{A}(\frac{\Delta t}{2}) \to \text{O} \to \text{A}(\frac{\Delta t}{2}) \to \text{B}(\frac{\Delta t}{2})$ 分裂，O 步使用 Ornstein–Uhlenbeck 精确更新：

  $$c_1 = e^{-\gamma \Delta t}, \qquad \mathbf{v} \leftarrow c_1\mathbf{v} + \sqrt{(1 - c_1^2)\frac{k_B T}{m}}\,\boldsymbol{\eta}, \qquad \boldsymbol{\eta} \sim \mathcal{N}(0, I_d)$$

- **`Minimize`**：能量最速下降，$\Delta\mathbf{x} = \operatorname{clip}\!\left(\frac{\Delta t}{m}\mathbf{F}, v_{\max}\Delta t\right)$，$\mathbf{v} = \mathbf{0}$。
- **控温器**（在 `VelocityVerlet` 下生效）：
  - **Berendsen**：$\lambda = \sqrt{\max\!\left(1 + \Delta t \cdot s_{\text{couple}}\left(\dfrac{v_{\text{target}}^2}{\max(\langle v^2 \rangle, 0.1)} - 1\right), 0.01\right)}$，$\mathbf{v} \leftarrow \lambda\mathbf{v}$。
  - **Nose–Hoover**：$Q = \max(d N \max(k_B T, 0.05) \cdot 10, 1)$，$\dot{\xi} = \dfrac{2K - d N k_B T}{Q}$，$\xi \leftarrow \operatorname{clamp}(\xi + \Delta t\,\dot{\xi}, -10, 10)$，$\mathbf{v} \leftarrow \exp(\operatorname{clamp}(-\xi\Delta t, -0.5, 0.5))\mathbf{v}$。
  - **Langevin**：步末施加 OU 随机控温。

### 6. 统计物理与结构分析 / Statistical Mechanics & Structural Analytics

- **热力学与维里压强**（[thermo.rs](crates/hive-analytics/src/thermo.rs)）：

  $$K = \frac{1}{2}\sum_{i=1}^N m_i \|\mathbf{v}_i\|^2, \qquad T = \frac{2K}{d N}, \qquad P = \frac{2K + W}{d V}$$

- **麦克斯韦–玻尔兹曼速率分布**（[velocity.rs](crates/hive-analytics/src/velocity.rs)）：对质量为 $m_s$ 的物种（$T_{\text{eff}} = T / m_s$）：

  $$f_{\text{2D}}(v) = \frac{v}{T_{\text{eff}}} \exp\!\left(-\frac{v^2}{2 T_{\text{eff}}}\right), \qquad f_{\text{3D}}(v) = \sqrt{\frac{2}{\pi}}\frac{v^2}{T_{\text{eff}}^{3/2}} \exp\!\left(-\frac{v^2}{2 T_{\text{eff}}}\right)$$

- **径向分布函数 $g(r)$**（[rdf.rs](crates/hive-analytics/src/rdf.rs)）：MIC 空间网格加速统计，$V_{\text{shell}}^{\text{2D}} = 2\pi r_{\text{mid}}\Delta r$，$V_{\text{shell}}^{\text{3D}} = \frac{4}{3}\pi(r_{\text{hi}}^3 - r_{\text{lo}}^3)$（当 $N > 8000$ 时均匀抽样 8000 个中心原子）。
- **均方位移与爱因斯坦扩散系数**（[msd.rs](crates/hive-analytics/src/msd.rs)）：按持久 `orig_id` 追踪连续未包裹位移：

  $$\text{MSD}(t) = \frac{1}{N}\sum_{i=1}^N \|\mathbf{x}_i^{\text{unwrapped}}(t) - \mathbf{x}_i^{\text{unwrapped}}(t_0)\|^2, \qquad D = \frac{\text{MSD}(t)}{2 d (t - t_0)}$$

- **键取向序参量 $\psi_4, \psi_6$ 与 3D Steinhardt $q_4, q_6$**（[order.rs](crates/hive-analytics/src/order.rs)）：自动估计第一配位壳截断半径 $r_c = 1.30 \cdot \operatorname{median}(d_{\min})$：

  $$\psi_m(i) = \left|\frac{1}{N_b(i)}\sum_{j \in \mathcal{N}(i)} e^{i m \theta_{ij}}\right| \;(m \in \{4,6\}), \qquad q_l(i) = \sqrt{\frac{4\pi}{2l+1}\sum_{m=-l}^{l}\left|\frac{1}{N_b(i)}\sum_{j \in \mathcal{N}(i)} Y_{lm}(\hat{\mathbf{r}}_{ij})\right|^2} \;(l \in \{4,6\})$$

- **通用 DBSCAN 聚类**（[clustering.rs](crates/hive-analytics/src/clustering.rs)）：MIC 空间网格加速，支持指定单物种或全物种（`species_filter: None`），输出按簇大小降序编号（`0` 为最大簇，`-1` 为噪声）及尺寸直方图。

---

## 安装与构建 / Build & Installation

### 环境要求 / Prerequisites
- **Rust 工具链**：1.78+（测试环境已通过 `rustc 1.99.1`），含 `rustfmt` 与 `clippy`。
- **GPU**：支持 Vulkan / DirectX 12 / Metal 的显卡（用于 `hive-gpu` 计算与 GUI 渲染；CPU `cpu_sim` 与 `hive-analytics` 无需 GPU 亦可编译运行）。
- **Linux 桌面构建依赖（仅 Ubuntu/Debian 编译 GUI 需要）**：
  ```bash
  sudo apt-get update && sudo apt-get install -y \
    pkg-config libfontconfig1-dev libwayland-dev libxkbcommon-dev \
    libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
  ```

### 编译与测试 / Build & Test

```bash
git clone https://github.com/FelixJiashengFu/particle-hive-rs.git
cd particle-hive-rs

# 编译发行版二进制 / Build release binary
cargo build --release -p hive-app

# 运行全工作区测试 / Run all 45 workspace tests (needs GPU adapter for hive-gpu)
cargo test --workspace
```

---

## 使用指南 / CLI & GUI Usage Guide

### 1. 交互式科学工作室 / Interactive GUI Mode

```bash
# 默认启动（加载 01_morse_liquids 2D 预设）
./target/release/particle-hive-rs

# 启动时直接加载内置预设或外部 YAML 文件
./target/release/particle-hive-rs gui --preset water_hexagonal_ice
./target/release/particle-hive-rs path/to/custom.yml

# 自动化截图与退出（用于 headless / QA 检查）
./target/release/particle-hive-rs gui --preset water_hexagonal_ice --exit-after-frames 20 --screenshot out.png
```

**常用快捷键与鼠标交互 / Shortcuts & Viewport Controls:**
- `Space`：播放 / 暂停；`.`：单步前进 1 pass；`R`：重置粒子与统计；`Esc`：取消选中粒子。
- 数字键 `1`–`8` 切换工具：`1` Orbit、`2` Inspect（左键点击任意粒子弹出 HUD 显示 ID/位置/速度/受力/势能/配位数/簇 ID/序参量）、`3` Attract、`4` Repel、`5` Vortex、`6` Heat、`7` Freeze、`8` Spawn。
- **3D 视图**：左键拖拽旋转（Orbit），右键/中键平移（Pan），滚轮缩放；在笔刷工具下滚轮直接调节笔刷半径，右键旋转视角。
- **拖拽加载**：直接将本地 `.yml` / `.yaml` 文件拖入窗口即可热加载。

### 2. 无头命令行模式 / Headless CLI Subcommands

```bash
# 列出全部 10 个内置预设 / List all 10 curated presets
particle-hive-rs presets

# 校验一个或多个 YAML 文件（包含 0ffz/particle-hive 原生配置）
particle-hive-rs validate presets/*.yml custom.yml

# 无头运行并导出 Extended XYZ (OVITO)、热力学 CSV、汇总 JSON 与最终 PNG
particle-hive-rs run presets/03_water_hexagonal_ice.yml \
  --steps 1500 --backend gpu --seed 42 \
  --out-xyz water.xyz --xyz-every 100 \
  --out-csv thermo.csv --out-json summary.json \
  --render-png water.png --width 1440 --height 900

# 渲染高分辨率图像（支持按簇 Cluster / 序参量 Order / 速度 / 受力 / 势能着色）
particle-hive-rs render --preset 07_ionic_nacl_crystal \
  --steps 1500 --bonds --color-mode type --colormap inferno \
  --width 1440 --height 900 --out nacl.png

# 运行 GPU vs CPU 性能基准 / Run GPU & CPU benchmarks
particle-hive-rs bench --counts 1000,10000,50000,100000 --steps 300 --backend gpu
particle-hive-rs bench --counts 1000,10000 --steps 100 --backend cpu
```

---

## 10 个内置科学预设 / 10 Built-in Curated Presets

| ID | 维度 | 默认 $N$ | 核心物理 / 亮点 |
| --- | :---: | ---: | --- |
| `01_morse_liquids` | 2D | 2,048 | 配体–单体双组分 Morse 液体混合 + `!param` 实时滑块 + 键渲染 |
| `02_ab_dimers` | 2D | 512 | 短程强 A–B Morse 键 + 宽程同种空间屏蔽，形成离散 A–B 二聚体 |
| `03_water_hexagonal_ice` | 3D | 500 | 5-位点 TIP5P 水分子（含隐藏孤对电子 L1/L2）+ 3 阶段退火成六方冰 Ice Ih |
| `04_rocksalt_striped` | 2D | 512 | Pretti et al. (2019) 胶体相变：高温流体 $\to$ 正方岩盐 $\to$ 条纹六方相 |
| `05_tersoff_covalent` | 2D | 800 | 简化 Tersoff 键序共价网络（含 $\beta, n, A, B$ 实时调参滑块） |
| `06_stillinger_weber_3d` | 3D | 512 | 真三体角势 Stillinger–Weber 驱动 3D 四面体硅网络自组装 |
| `07_ionic_nacl_crystal` | 3D | 512 | $\text{Na}^+/\text{Cl}^-$ WCA 硬核 + 屏蔽 Yukawa 静电结晶 + 发光离子键 |
| `08_gravity_sedimentation` | 2D | 1,500 | 软墙盒子内重/轻双物种在向下重力下的沉降分层（Langevin BAOAB） |
| `09_catalytic_reaction` | 2D | 900 | 临近催化反应 $A + C \to B + C$ 与自发衰变 $B \to A$ 动态稳态 |
| `10_benchmark_100k` | 2D | 100,000 | 10 万粒子氩 Morse 流体 GPU 空间哈希高吞吐基准 |

---

## YAML 配置格式与 `!param` / 退火 / 反应指南

`particle-hive-rs` 完全兼容上游 `0ffz/particle-hive` 的所有 YAML（包括 `interactions -> force -> pair` 与 `interactions -> pair -> force` 两种写法、`coulomb` 别名以及 6 位十六进制颜色），同时新增了退火、双分子反应与成键规则配置：

```yaml
name: "Custom Reactive Crystal"
simulation:
  count: 512
  minGridSize: 10.0
  dT: 0.0025
  conversionRate: 50
  maxVelocity: 10.0
  maxForce: 5000.0
  targetVelocity: !param;min=0.5;max=14.0 4.2   # 自动生成 Live Params 滑块 / Auto UI slider
  targetVelocityStrength: 3.0
  threeDimensions: false
  boundary: periodic        # periodic | softWall | reflect
  integrator: velocityVerlet # velocityVerlet | langevin | minimize
  thermostat: berendsen     # none | berendsen | langevin | noseHoover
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
  - name: "Cool to Ordered Phase"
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
    style: solid            # solid | dashed | glow
    color: "#94a3b8"
    radius: 0.22
```

---

## 开源许可与致敬 / License & Acknowledgment

- 本项目采用 **MIT License** 开源，详见 [LICENSE](LICENSE)（Copyright © 2026 FelixJiashengFu）。
- 感谢 [0ffz/particle-hive](https://github.com/0ffz/particle-hive) 开创性的基于 YAML + WebGPU 的交互式粒子物理沙盒设计；本项目在保持 YAML 生态完全兼容的前提下，使用 Rust、`wgpu 30`、`egui 0.38` 与多级 WGSL 计算管线重新实现并大幅拓展了其物理力场、真三体相互作用、3D 光线渲染及科研统计分析能力。
