<p align="center"><img src="docs/assets/icon.png" width="128" height="128" alt="particle-hive-rs app icon"></p>

# particle-hive-rs

🌐 **English** | [简体中文](README.zh-CN.md) | [Architecture Guide](docs/ARCHITECTURE.md) | [⬇️ Download v0.3.0 Release](https://github.com/FelixJiashengFu/particle-hive-rs/releases/latest)

[![GitHub Release](https://img.shields.io/github/v/release/FelixJiashengFu/particle-hive-rs?label=Release&color=10b981)](https://github.com/FelixJiashengFu/particle-hive-rs/releases/latest)
[![CI](https://github.com/FelixJiashengFu/particle-hive-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/FelixJiashengFu/particle-hive-rs/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

**Next-generation GPU force-field & molecular dynamics simulator in pure Rust (`wgpu 30` + `egui 0.38`), featuring analytic 3D ray-cast rendering, true 3-body angular potentials, and real-time statistical mechanics.**  
**基于纯 Rust (`wgpu 30` + `egui 0.38`) 的新一代 GPU 力场与分子动力学交互式仿真平台，内置解析 3D 光线追踪球体渲染、真三体角势与实时统计物理分析。**

> **New in v0.3.0 — Liquid Glass Studio:** **30 themes** in the manner of [Yejian PDF](https://github.com/FelixJiashengFu/Yejian-PDF)'s reading backgrounds (solid, gradient, texture and atmosphere backdrops drawn by a procedural shader, light *and* dark glass panels, 8 accents, a custom backdrop editor) · **dockable panels** that snap to any edge or float, share an edge with a divider, resize from the side facing the scene and flick away to a peek tab · a **statistics** layer (block-averaged error bars, drift tests, heat capacity, diffusion fit with the anomalous exponent, coordination numbers, `S(q)`, density profiles) — and the whole interface rebuilt as floating **liquid glass** over a full-window simulation. The glass is a WGSL port of the lens shader of [Liquid Glass UI](https://liquidglass.onemorethink.dev/docs) (MIT): refraction with an RGB split at the rim, frost read from a mip chain of the live scene, rim light, fresnel, inner shading, a warm caustic, a rim that mirrors the particles beside it, and a soft drop shadow — all in one instanced draw. Tabs and the tool rail select with a glass **lens that travels on a spring**; a **command palette** (`Ctrl/⌘ K`), a **shortcut sheet** (`F1`), **glass toasts**, resizable side cards, saved preferences, *Reduce transparency* / *Reduce motion*, a camera **turntable**, **follow-the-particle**, smooth camera glides, a live **colour legend** with range lock, a **gradient backdrop**, **PNG frame-sequence recording**, an NVE **energy-drift** readout — and a round of fixes (see [What changed in v0.3.0](#what-changed-in-v030)).
>
> *v0.2.0:* live bilingual `EN / 中文` interface with OS-locale detection, `--lang zh|en`, CJK font fallback and a custom app icon.

---

## ⬇️ Release Download & Quickstart

Download a prebuilt archive from [**GitHub Releases (v0.3.0)**](https://github.com/FelixJiashengFu/particle-hive-rs/releases/latest) — each package bundles the `particle-hive-rs` binary, all 10 curated `presets/*.yml`, documentation, and `LICENSE`.

| Platform | Architecture / GPU Backend | Archive |
| --- | --- | --- |
| **Windows** | `x86_64` (Vulkan / DirectX 12) | [`particle-hive-rs-v0.3.0-windows-x86_64.zip`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.0/particle-hive-rs-v0.3.0-windows-x86_64.zip) |
| **macOS** | Apple Silicon `aarch64` (Metal) | [`particle-hive-rs-v0.3.0-macos-aarch64.tar.gz`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.0/particle-hive-rs-v0.3.0-macos-aarch64.tar.gz) |
| **macOS** | Intel `x86_64` (Metal) | [`particle-hive-rs-v0.3.0-macos-x86_64.tar.gz`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.0/particle-hive-rs-v0.3.0-macos-x86_64.tar.gz) |
| **Linux** | `x86_64` (Vulkan), glibc ≥ 2.39 (Ubuntu 24.04+) | [`particle-hive-rs-v0.3.0-linux-x86_64.tar.gz`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.0/particle-hive-rs-v0.3.0-linux-x86_64.tar.gz) |
| **Checksums** | SHA-256 verification | [`SHA256SUMS.txt`](https://github.com/FelixJiashengFu/particle-hive-rs/releases/download/v0.3.0/SHA256SUMS.txt) |

**Unzip & Launch:**

```powershell
# Windows (PowerShell)
Expand-Archive .\particle-hive-rs-v0.3.0-windows-x86_64.zip -DestinationPath .
cd .\particle-hive-rs-v0.3.0-windows-x86_64
.\particle-hive-rs.exe
```

```bash
# macOS / Linux
tar -xzf particle-hive-rs-v0.3.0-<platform>.tar.gz
cd particle-hive-rs-v0.3.0-<platform>
./particle-hive-rs
```

> **Dive Deeper:** See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the 4-crate design, WGSL compute/render pipeline, GPU Blelloch prefix-sum spatial hash, and memory layout. Inspired by [0ffz/particle-hive](https://github.com/0ffz/particle-hive) with **100% backward YAML compatibility**.

---

## Visual & Physics Gallery

### Liquid Glass Studio (v0.3.0)

![particle-hive-rs Liquid Glass Studio](docs/assets/studio_gui.png)

*The simulation fills the window; the dock, the tool rail, the panels, the camera capsule and the status bar float over it as dark frosted glass that refracts and mirrors the particles beneath and beside it (`01_morse_liquids`, command palette open). Screenshots in this section were captured on Mesa's software rasterizer (`llvmpipe`), hence the single-digit FPS readout; on a desktop GPU the studio runs at display rate.*

#### 30 themes, light or dark

![Six of the thirty themes](docs/assets/studio_themes_grid.png)

*Six of the thirty themes (`gui --theme <id>`, or *Appearance* in the inspector; `particle-hive-rs themes` lists them). Themes follow the four background families of Yejian PDF — solid, gradient, texture (linen, paper grain, marble, wood, terrazzo, charcoal) and atmosphere (starry sky, candlelight, rain on a window, tundra mist, sunset, blank space) — plus six studio themes made for particles. Light themes get light glass, ink text and darker accents, all contrast-checked (text ≥ 7:1 on its panel in a unit test).*

<details>
<summary><b>The Appearance tab: swatch cards, group filters, accents, a custom backdrop (<code>--theme rice_paper --lang zh</code>)</b></summary>

![Appearance tab on the Rice Paper theme](docs/assets/studio_themes.png)

</details>

#### Panels that dock anywhere

![Workbench on the left, inspector as a bottom drawer, on the Linen theme](docs/assets/studio_drawer.png)

*Drag a panel by the grip on its top edge: near an edge it docks there (a preview shows where), anywhere else it floats. Two panels on one edge share it with a divider; the edge facing the scene resizes; a fast flick toward an edge puts a panel away and leaves a small tab there to pull it back. The camera glides so the scene stays centred in whatever space is left. Arrangements: `--layout classic | mirrored | bottom-drawer | stacked-right | floating | focus`, the ▦ Layout menu, or the command palette.*

<details>
<summary><b>Statistics in the Analytics tab (<code>--lang zh</code>)</b></summary>

![Statistics card with block-averaged errors](docs/assets/studio_gui_zh.png)

</details>

<details>
<summary><b>Particle inspector, and the brush popover on the Graphite theme</b></summary>

![Inspector and glass cards over the NaCl crystal](docs/assets/studio_inspect.png)

![Brush popover next to the tool rail](docs/assets/studio_brush.png)

</details>

### High-Resolution Physics Renders (`1440×900`, RTX 2080)

| A–B Selective Dimers (2D, `800 steps`) | TIP5P 3D Hexagonal Ice Ih (`1500 steps`) |
| :---: | :---: |
| ![A-B Dimers](docs/assets/ab_dimers.png) | ![Water Hexagonal Ice](docs/assets/water_ice.png) |
| Strong short-range A–B Morse bond + wide A–A/B–B steric shield forming discrete AB dimers (`02_ab_dimers.yml`) | 5-site TIP5P water (O + H1/H2 + hidden lone pairs L1/L2) annealing into a tetrahedral H-bond network (`03_water_hexagonal_ice.yml`) |

| Colloidal Rocksalt → Striped (2D, `1500 steps`) | Ionic NaCl Crystal Self-Assembly (3D, `1500 steps`) |
| :---: | :---: |
| ![Rocksalt to Striped](docs/assets/rocksalt_striped.png) | ![Ionic NaCl Crystal](docs/assets/ionic_nacl.png) |
| Reproduces Pretti et al. (*Science Advances*, 2019): fluid → square rocksalt → striped hexagonal phase (`04_rocksalt_striped.yml`) | Charged Na⁺/Cl⁻ ions with WCA hard cores and screened Yukawa electrostatics crystallizing under PBC (`07_ionic_nacl_crystal.yml`) |

---

## Capability Comparison vs `0ffz/particle-hive`

| Capability | `0ffz/particle-hive` | `particle-hive-rs` |
| --- | --- | --- |
| **Architecture & UI Stack** | Kotlin Multiplatform + Kool (JVM Vulkan/OpenGL & JS WebGPU) | **Pure Rust (`wgpu 30` + `eframe`/`egui 0.38` + `egui_plot 0.39`)**, native studio GUI + headless CLI |
| **Compute Backends** | GPU shader simulation | **WGSL GPU compute + Rayon multi-core CPU reference (`CpuSimulation`)** with cross-backend parity tests |
| **Pairwise Potentials** | Core pairwise potentials (LJ, Morse, simplified Tersoff, etc.) | **9 full pairwise potentials**: Lennard-Jones, Morse, TersoffSimple, Yukawa/Coulomb, WCA, Buckingham (with $`C^1`$ short-range wall guard), Harmonic, Mie $`(n, m)`$, Gaussian |
| **Many-Body Angular Potential** | Coordination-based simplified Tersoff | **True 3-body Stillinger–Weber** (exact analytical gradients, lock-free 32-neighbor cache) |
| **External / Individual Forces** | Gravity / constant force | **5 external forces**: Gravity, ElectricField, MagneticField (Lorentz), Vortex, HarmonicTrap |
| **Boundary Conditions** | Box constraints / soft walls | **Periodic (MIC + continuous unwrapped coordinates)**, **SoftWall (WCA)**, **Reflect (specular)** |
| **Integrators & Thermostats** | Velocity Verlet + target $`\langle v^2 \rangle`$ scaling | **VelocityVerlet / Langevin (BAOAB) / Minimize**; **None (NVE) / Berendsen / Langevin / Nose–Hoover** + multi-stage annealing |
| **Reactions** | Spontaneous per-species `convertTo` | **`convertTo` + proximity pair reactions (`A + B → C + D`)** with dual-end atomic CAS claims & energy barriers |
| **Spatial Grid & Reductions** | CPU-assisted / full-frame stats readback (issue #11) | **On-GPU 3-level Blelloch exclusive prefix sum** (up to `262,144` cells, zero CPU roundtrip) + **GPU tree reduction** (`16 B` stats readback) |
| **Small $`N`$ Safety** | `< 64` particle dispatch bounds hazard (issue #8) | Explicit `id >= particle_count` guards on all compute entry points; **`N ∈ {0, 1, 2, 7, 31}` verified panic-free & NaN-free** |
| **3D Rendering** | Kool 2D/3D particle rendering | **Analytic view-space ray-sphere impostors (`frag_depth`)**, dual-light Blinn-Phong + Fresnel + AO + fog, **indirect 3D bond cylinders** (`Solid` / `Dashed` / `Glow`) |
| **Coloring & Colormaps** | Basic species/property coloring | **7 coloring modes** (`Type`, `Speed`, `Force`, `PotentialEnergy`, `Neighbors`, `Cluster`, `OrderParam`) × **6 scientific colormaps** (`Inferno`, `Viridis`, `Plasma`, `Magma`, `Turbo`, `Coolwarm`) |
| **Analytics & Clustering** | Hardcoded `"monomer"` cluster target | Live $`E_k, E_p, E_{\text{tot}}, T, \langle v^2 \rangle, P`$; speed histogram + 2D/3D Maxwell–Boltzmann; MIC $`g(r)`$; MSD & $`D`$; **2D ψ₄/ψ₆ & 3D Steinhardt q₄/q₆**; **universal spatial-grid DBSCAN** |
| **GUI Localization** | English-only interface | **Live bilingual English / 简体中文 UI**: one-click toolbar toggle, OS-locale auto-detection, `--lang zh\|en` override, cross-platform CJK font fallback |
| **Interface** | Panels over a viewport | **Liquid glass over a full-window scene** (WGSL port of Liquid Glass UI): spring-driven lens tabs and tool rail, command palette, toasts, inspector card, saved preferences, Reduce transparency / motion |
| **Config & Export** | YAML scenes + `!param` sliders | **100% `0ffz/particle-hive` YAML compatibility** (with UTF-8 BOM & multilingual comments) + live YAML hot-reload + **Extended XYZ / CSV / JSON / PNG** |

---

## Measured Performance Benchmarks (RTX 2080 vs Rayon CPU)

Measured directly with `target\release\particle-hive-rs.exe bench` on `10_benchmark_100k` (constant-density 2D Morse argon, box scaled by $`\sqrt{N}`$). Hardware: **NVIDIA GeForce RTX 2080** GPU vs **AMD Ryzen 9 9950X3D (16 cores / 32 threads)** Rayon CPU.

| Particle Count $`N`$ | Backend | Steps | Wall Time (ms) | ms / step | Throughput (M particle-steps/s) | GPU vs CPU Speedup (Same $`N`$) |
| ---: | :---: | ---: | ---: | ---: | ---: | :---: |
| `1,000` | GPU (RTX 2080) | 300 | `73.70` | `0.2457` | `4.07` | `0.97×` *(dispatch-bound)* |
| `1,000` | CPU (Rayon 32T) | 100 | `23.73` | `0.2373` | `4.21` | `1.00×` |
| `10,000` | GPU (RTX 2080) | 300 | `83.53` | `0.2784` | `35.91` | **`5.30×`** |
| `10,000` | CPU (Rayon 32T) | 100 | `147.50` | `1.4750` | `6.78` | `1.00×` |
| `50,000` | GPU (RTX 2080) | 300 | `245.24` | `0.8175` | `61.17` | — |
| `100,000` | GPU (RTX 2080) | 300 | `422.45` | `1.4082` | **`71.01`** | — |

---

## Mathematical Formulation

All equations below are verified directly against [potentials.rs](crates/hive-core/src/potentials.rs), [cpu_sim.rs](crates/hive-core/src/cpu_sim.rs), [forces_and_step.wgsl](crates/hive-gpu/src/shaders/forces_and_step.wgsl), [verlet_half.wgsl](crates/hive-gpu/src/shaders/verlet_half.wgsl), [reduce_stats.wgsl](crates/hive-gpu/src/shaders/reduce_stats.wgsl), and [crates/hive-analytics/src](crates/hive-analytics/src).

### 1. Sign & Minimum Image Convention

For particles $`i`$ and $`j`$, let $`\mathbf{r}_{ij} = \mathbf{x}_i - \mathbf{x}_j`$. Under `Periodic` boundaries, the Minimum Image Convention (MIC) wraps each active axis:

```math
\Delta x_\alpha \leftarrow \Delta x_\alpha - L_\alpha \operatorname{round}\left(\frac{\Delta x_\alpha}{L_\alpha}\right), \qquad r = \|\mathbf{r}_{ij}\|, \qquad \hat{\mathbf{r}}_{ij} = \frac{\mathbf{r}_{ij}}{r}
```

Positive scalar force $`F(r) \gt 0`$ is **repulsive** (pushes $`i`$ along $`+\hat{\mathbf{r}}_{ij}`$), and negative $`F(r) \lt 0`$ is **attractive**:

```math
F(r) = -\frac{\mathrm{d}V(r)}{\mathrm{d}r}, \qquad \mathbf{F}_{ij} = F(r)\,\hat{\mathbf{r}}_{ij}, \qquad U_i \mathrel{+}= \frac{1}{2}V(r), \qquad W_i \mathrel{+}= \frac{1}{2}r F(r)
```

### 2. All 9 Pairwise Potentials

1. **Lennard-Jones (12-6)** (`lennardJones`):

```math
V_{\text{LJ}}(r) = 4\varepsilon\left[\left(\frac{\sigma}{r}\right)^{12} - \left(\frac{\sigma}{r}\right)^6\right], \qquad F_{\text{LJ}}(r) = \frac{24\varepsilon}{r}\left[2\left(\frac{\sigma}{r}\right)^{12} - \left(\frac{\sigma}{r}\right)^6\right]
```

*(Clamped with $`r \ge 10^{-4}`$; the WGSL kernel additionally caps $`\sigma/r \le 20.0`$ to avoid single-precision overflow.)*

2. **Morse** (`morse`, shifted by $`-D_e`$ so $`V(\infty) = 0`$ and $`V(r_e) = -D_e`$):

```math
V_{\text{Morse}}(r) = D_e\left[\left(1 - e^{-a(r - r_e)}\right)^2 - 1\right], \qquad F_{\text{Morse}}(r) = -2 a D_e e^{-a(r - r_e)}\left(1 - e^{-a(r - r_e)}\right)
```

3. **Simplified Bond-Order Tersoff** (`tersoff_simple`):  
   Smooth cutoff $`f_c(r)`$ with `cutoffR` $`= R`$ and `cutoffD` $`= D`$:

```math
f_c(r) = \begin{cases} 1, & r \le R - D \\ \dfrac{1}{2} - \dfrac{1}{2}\sin\left(\dfrac{\pi}{2}\dfrac{r - R}{D}\right), & R - D < r < R + D \\ 0, & r \ge R + D \end{cases}
```

   Local coordination number $`z_i = \sum_{j \ne i} f_c(r_{ij})`$ and bond-order factor $`b_{ij}(z_i) = \left(1 + (\beta z_i)^n\right)^{-1/(2n)}`$:

```math
V_{\text{Tersoff}}(r, z_i) = f_c(r)\left(A e^{-\lambda_1 r} - b_{ij}(z_i) B e^{-\lambda_2 r}\right), \qquad F_{\text{Tersoff}}(r, z_i) = -\left.\frac{\partial V_{\text{Tersoff}}}{\partial r}\right|_{z_i}
```

   *(Evaluates the radial derivative at fixed $`z_i`$, matching `0ffz/particle-hive`.)*

4. **Screened Coulomb / Yukawa** (`yukawa` / `coulomb`):  
   When YAML specifies `coulomb: { k }` without an explicit `strength`, `hive-core` sets $`S = k q_a q_b`$ and $`\kappa = 0`$.

```math
V_{\text{Yukawa}}(r) = \begin{cases} S\dfrac{e^{-\kappa r}}{r} - V_{\text{shift}}, & r < r_{\text{cut}} \text{ or } r_{\text{cut}} \le 0 \\ 0, & r \ge r_{\text{cut}} > 0 \end{cases}, \qquad F_{\text{Yukawa}}(r) = S\frac{e^{-\kappa r}}{r}\left(\frac{1}{r} + \kappa\right)
```

   where $`V_{\text{shift}} = S e^{-\kappa r_{\text{cut}}} / r_{\text{cut}}`$ when $`r_{\text{cut}} \gt 0`$, and $`0`$ otherwise.

5. **Weeks–Chandler–Andersen (WCA)** (`wca`):

```math
r_{\text{cut}} = 2^{1/6}\sigma, \qquad V_{\text{WCA}}(r) = \begin{cases} V_{\text{LJ}}(r) + \varepsilon, & r < r_{\text{cut}} \\ 0, & r \ge r_{\text{cut}} \end{cases}, \qquad F_{\text{WCA}}(r) = \begin{cases} F_{\text{LJ}}(r), & r < r_{\text{cut}} \\ 0, & r \ge r_{\text{cut}} \end{cases}
```

6. **Buckingham (exp-6) with Soft-Core Wall Guard** (`buckingham`):  
   For $`r \ge r_{\min}`$:

```math
V_{\text{Buck}}(r) = A e^{-Br} - \frac{C}{r^6}, \qquad F_{\text{Buck}}(r) = A B e^{-Br} - \frac{6C}{r^7}
```

   When $`r_{\min} \gt 0`$ and $`r \lt r_{\min}`$, the potential switches to a $`C^1`$-continuous quadratic wall ($`F_0 = \max(F_{\text{Buck}}(r_{\min}), 10)`$) to prevent short-range collapse from $`-C/r^6`$:

```math
V_{\text{wall}}(r) = V_{\text{Buck}}(r_{\min}) + F_0(r_{\min} - r) + 250(r_{\min} - r)^2, \qquad F_{\text{wall}}(r) = F_0 + 500(r_{\min} - r)
```

7. **Harmonic Spring** (`harmonic`, active for $`r \lt r_{\text{cut}}`$ or all $`r`$ if $`r_{\text{cut}} \le 0`$):

```math
V_{\text{Harm}}(r) = \frac{1}{2}k(r - r_0)^2, \qquad F_{\text{Harm}}(r) = -k(r - r_0)
```

8. **Generalized Mie** $`(n, m)`$ (`mie`, falls back to $`(12, 6)`$ if $`n, m \le 0`$ or $`|n - m| \lt 10^{-3}`$):

```math
C(n, m) = \frac{n}{n - m}\left(\frac{n}{m}\right)^{\frac{m}{n - m}}, \qquad V_{\text{Mie}}(r) = C\varepsilon\left[\left(\frac{\sigma}{r}\right)^n - \left(\frac{\sigma}{r}\right)^m\right], \qquad F_{\text{Mie}}(r) = \frac{C\varepsilon}{r}\left[n\left(\frac{\sigma}{r}\right)^n - m\left(\frac{\sigma}{r}\right)^m\right]
```

9. **Gaussian Core / Well** (`gaussian`):

```math
V_{\text{Gauss}}(r) = A \exp\left(-\frac{(r - r_0)^2}{2\sigma^2}\right), \qquad F_{\text{Gauss}}(r) = A \frac{r - r_0}{\sigma^2} \exp\left(-\frac{(r - r_0)^2}{2\sigma^2}\right)
```

### 3. True 3-Body Stillinger–Weber (`stillinger_weber`)

Within cutoff $`r_{\text{cut}} = a\sigma`$, Stillinger–Weber sums a two-body term $`V_2(r)`$ and a three-body angular term $`V_3(\mathbf{u}, \mathbf{v})`$ around apex $`i`$ with neighbors $`j, k`$ ($`\mathbf{u} = \mathbf{x}_j - \mathbf{x}_i`$, $`\mathbf{v} = \mathbf{x}_k - \mathbf{x}_i`$, $`\cos\theta_{jik} = \hat{\mathbf{u}}\cdot\hat{\mathbf{v}}`$):

```math
V_2(r) = \varepsilon A \left[B\left(\frac{r}{\sigma}\right)^{-p} - \left(\frac{r}{\sigma}\right)^{-q}\right]\exp\left(\frac{\sigma}{r - a\sigma}\right)
```

```math
V_3(\mathbf{u}, \mathbf{v}) = \varepsilon \lambda \exp\left(\frac{\gamma\sigma}{r_{ij} - a\sigma} + \frac{\gamma\sigma}{r_{ik} - a\sigma}\right)\left(\cos\theta_{jik} - \cos\theta_0\right)^2
```

Both `CpuSimulation` and `forces_and_step.wgsl` evaluate exact analytical gradients $`\mathbf{F}_j = -\nabla_{\mathbf{u}} V_3`$, $`\mathbf{F}_k = -\nabla_{\mathbf{v}} V_3`$, and $`\mathbf{F}_i = -(\mathbf{F}_j + \mathbf{F}_k)`$, conserving linear momentum and NVE energy (`< 0.3%` drift in tests; virial $`W_3 = \mathbf{u}\cdot\mathbf{F}_j + \mathbf{v}\cdot\mathbf{F}_k`$, PE split $`V_3/3`$ per atom).

### 4. All 5 Individual / External Forces

1. **Gravity** (`gravity`): $`\mathbf{F} = m\mathbf{g}`$, $`V = -m\mathbf{g}\cdot\mathbf{x}`$ (scalar `force` acts along $`Y`$ for `ConstantForce` compatibility).
2. **Electric Field** (`electric_field`): $`\mathbf{F} = q_{\text{eff}}\mathbf{E}`$, $`V = -q_{\text{eff}}\mathbf{E}\cdot\mathbf{x}`$, where $`q_{\text{eff}} = q`$ if $`|q| \gt 10^{-6}`$, else $`1`$.
3. **Magnetic Field** (`magnetic_field`): Lorentz force $`\mathbf{F} = q_{\text{eff}}(\mathbf{v}\times\mathbf{B})`$, $`V = 0`$ (zero work; preserves kinetic energy).
4. **Vortex** (`vortex`): Swirls around the $`Z`$ axis centered at $`\mathbf{c}`$, with $`\mathbf{d}_{xy} = (x - c_x, y - c_y, 0)`$ and $`\rho = \sqrt{\max(\|\mathbf{d}_{xy}\|^2, 1)}`$:

```math
\mathbf{F}_{\text{vortex}} = s_{\text{tang}}\frac{(-d_y, d_x, 0)}{\rho} - s_{\text{inward}}\frac{\mathbf{d}_{xy}}{\rho}
```

5. **Harmonic Trap** (`harmonic_trap`): $`\mathbf{F} = -k(\mathbf{x} - \mathbf{c})`$, $`V = \frac{1}{2}k\|\mathbf{x} - \mathbf{c}\|^2`$ ($`z`$ zeroed in 2D).

### 5. Integrators & Thermostats

All units are reduced MD units ($`k_B = 1`$). Following `0ffz/particle-hive`, `targetVelocity` specifies target mean-squared velocity $`v_{\text{target}}^2 = \langle v^2 \rangle = d \cdot k_B T`$ ($`d \in \{2, 3\}`$).

- **`VelocityVerlet`**: Symplectic two-half-kick + drift (`< 1%` NVE drift).
- **`Langevin` (BAOAB)**: Splitting $`\text{B}(\Delta t/2) \to \text{A}(\Delta t/2) \to \text{O} \to \text{A}(\Delta t/2) \to \text{B}(\Delta t/2)`$, where the O-step applies exact Ornstein–Uhlenbeck noise:

```math
c_1 = e^{-\gamma \Delta t}, \qquad \mathbf{v} \leftarrow c_1\mathbf{v} + \sqrt{(1 - c_1^2)\frac{k_B T}{m}}\,\boldsymbol{\eta}, \qquad \boldsymbol{\eta} \sim \mathcal{N}(0, I_d)
```

- **`Minimize`**: Steepest descent $`\Delta\mathbf{x} = \operatorname{clip}\left(\frac{\Delta t}{m}\mathbf{F},\, v_{\max}\Delta t\right)`$, $`\mathbf{v} = \mathbf{0}`$.
- **Thermostats** (active under `VelocityVerlet`):
  - **Berendsen**:

```math
\lambda = \sqrt{\max\left(1 + \Delta t \cdot s_{\text{couple}}\left(\frac{v_{\text{target}}^2}{\max(\langle v^2 \rangle, 0.1)} - 1\right),\, 0.01\right)}, \qquad \mathbf{v} \leftarrow \lambda\mathbf{v}
```

  - **Nose–Hoover**:

```math
Q = \max\left(d N \max(k_B T, 0.05)\cdot 10,\, 1\right), \qquad \dot{\xi} = \frac{2K - d N k_B T}{Q}, \qquad \xi \leftarrow \operatorname{clamp}(\xi + \Delta t\,\dot{\xi}, -10, 10)
```

```math
\mathbf{v} \leftarrow \exp\left(\operatorname{clamp}(-\xi\Delta t, -0.5, 0.5)\right)\mathbf{v}
```

  - **Langevin**: Applies the OU velocity update at the end of each Verlet step.

### 6. Statistical Mechanics & Structural Analytics

- **Thermodynamics & Virial Pressure** ([thermo.rs](crates/hive-analytics/src/thermo.rs)):

```math
K = \frac{1}{2}\sum_{i=1}^N m_i \|\mathbf{v}_i\|^2, \qquad T = \frac{2K}{d N}, \qquad P = \frac{2K + W}{d V}
```

- **Maxwell–Boltzmann Speed Distribution** ([velocity.rs](crates/hive-analytics/src/velocity.rs)): For species mass $`m_s`$ ($`T_{\text{eff}} = T / m_s`$):

```math
f_{\text{2D}}(v) = \frac{v}{T_{\text{eff}}} \exp\left(-\frac{v^2}{2 T_{\text{eff}}}\right), \qquad f_{\text{3D}}(v) = \sqrt{\frac{2}{\pi}}\frac{v^2}{T_{\text{eff}}^{3/2}} \exp\left(-\frac{v^2}{2 T_{\text{eff}}}\right)
```

- **Radial Distribution Function $`g(r)`$** ([rdf.rs](crates/hive-analytics/src/rdf.rs)): Spatial-grid MIC histogram normalized by exact 2D shell $`2\pi r_{\text{mid}}\Delta r`$ or 3D shell $`\frac{4}{3}\pi(r_{\text{hi}}^3 - r_{\text{lo}}^3)`$ (samples up to `8,000` reference centers when $`N \gt 8,000`$).
- **Mean Squared Displacement & Diffusion** ([msd.rs](crates/hive-analytics/src/msd.rs)): Keyed by persistent `orig_id` over unwrapped coordinates:

```math
\operatorname{MSD}(t) = \frac{1}{N}\sum_{i=1}^N \|\mathbf{x}_i^{\text{unwrapped}}(t) - \mathbf{x}_i^{\text{unwrapped}}(t_0)\|^2, \qquad D = \frac{\operatorname{MSD}(t)}{2 d (t - t_0)}
```

- **Orientational Order Parameters** ([order.rs](crates/hive-analytics/src/order.rs)): Automatic first-shell cutoff $`r_c = 1.30 \cdot \operatorname{median}(d_{\min})`$:

```math
\psi_m(i) = \left|\frac{1}{N_b(i)}\sum_{j \in \mathcal{N}(i)} e^{i m \theta_{ij}}\right| \;(m \in \{4,6\}), \qquad q_l(i) = \sqrt{\frac{4\pi}{2l+1}\sum_{m=-l}^{l}\left|\frac{1}{N_b(i)}\sum_{j \in \mathcal{N}(i)} Y_{lm}(\hat{\mathbf{r}}_{ij})\right|^2} \;(l \in \{4,6\})
```

- **Error bars that respect correlations** ([stats.rs](crates/hive-analytics/src/stats.rs)): neighbouring MD samples are correlated, so $`\sigma/\sqrt{n}`$ is far too optimistic. The standard error of each mean comes from Flyvbjerg–Petersen blocking (pairwise averaging until the estimate plateaus), which also gives the statistical inefficiency $`g = (\mathrm{SEM}/\mathrm{SEM}_{\text{naive}})^2`$ (≈ samples per independent sample). A least-squares drift is flagged when it exceeds three of its standard errors $`\mathrm{SEM}\sqrt{12}/\Delta t`$ — a sign the run has not equilibrated. The first part of the history (20 % by default) is discarded as equilibration.
- **Heat capacity from fluctuations**: canonical runs (Langevin, Nosé–Hoover) use total-energy fluctuations, microcanonical ones the Lebowitz–Percus–Verlet kinetic-energy formula; Berendsen and annealing runs are marked as not canonical:

```math
\frac{C_V}{N k_B}\Big|_{NVT} = \frac{\langle \delta E^2 \rangle}{N k_B^2 T^2}, \qquad \frac{C_V}{N k_B}\Big|_{NVE} = \frac{d/2}{1 - \dfrac{2\langle \delta K^2 \rangle}{d N k_B^2 T^2}}
```

- **Diffusion from the MSD slope**: $`D`$ is fitted on the long-time linear part ($`\operatorname{MSD} = 2dDt`$, skipping the ballistic start), with $`R^2`$ and the anomalous exponent $`\alpha`$ of $`\operatorname{MSD} \propto t^\alpha`$ (≈ 2 ballistic, 1 diffusive, < 1 caged).
- **Shells, coordination and structure factor**: the first peak and first minimum of $`g(r)`$, the coordination number $`n_c = 4\pi\rho\int_0^{r_{\min}} g(r) r^2\,dr`$ (2D: $`2\pi\rho\int g\,r\,dr`$), and $`S(q)`$ by a Lorch-windowed transform of $`g(r)`$ with its main peak $`q^*`$ (Hansen–Verlet: $`S(q^*) \gtrsim 2.8`$ at freezing in 3D):

```math
S_{\text{3D}}(q) = 1 + 4\pi\rho\int_0^{R} r^2\,[g(r)-1]\,\frac{\sin qr}{qr}\,w(r)\,dr, \qquad S_{\text{2D}}(q) = 1 + 2\pi\rho\int_0^{R} r\,[g(r)-1]\,J_0(qr)\,w(r)\,dr
```

- **Density profiles**: slab number densities per species along $`x`$, $`y`$ or $`z`$, and a segregation index (0 for a perfect mix, 1 for complete separation) from how far each slab's composition strays from the global one. Global $`\psi_6`$ / $`q_6`$ is also plotted over time, which shows crystallisation during annealing at a glance. All of it lands in the summary JSON under `statistics`.
- **Universal DBSCAN Clustering** ([clustering.rs](crates/hive-analytics/src/clustering.rs)): MIC spatial-grid DBSCAN supporting `species_filter: None` (all species) or specific species, returning cluster IDs ordered descending by size (`0` = largest cluster, `-1` = noise) and cluster size histograms.

---

## Build from Source

### Prerequisites
- **Rust Toolchain**: **Rust 1.95+** (required by `eframe`/`egui 0.38` & `egui_plot 0.39`; verified on `rustc 1.99.1`), including `rustfmt` and `clippy`.
- **GPU**: Vulkan, DirectX 12, or Metal compatible GPU for `hive-gpu` and the GUI (`hive-core` and `hive-analytics` also run headless on CPU without a GPU).
- **Linux Desktop Dependencies (Ubuntu/Debian)**:
  ```bash
  sudo apt-get update && sudo apt-get install -y --no-install-recommends \
    pkg-config libfontconfig1-dev libwayland-dev libxkbcommon-dev \
    libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
  ```

### Compile & Test

```bash
git clone https://github.com/FelixJiashengFu/particle-hive-rs.git
cd particle-hive-rs

# Build optimized release binary
cargo build --release -p hive-app

# Run the full workspace test suite (hive-gpu integration tests need a GPU adapter;
# Mesa's lavapipe works: `sudo apt-get install mesa-vulkan-drivers`)
cargo test --workspace

# GPU-free checks CI runs on Linux, Windows, and macOS: WGSL validation + all hive-gpu CPU unit tests
cargo test -p hive-gpu --test wgsl_validation
cargo test -p hive-gpu --lib

# GPU integration test suite (run in CI on Ubuntu 24.04 with Mesa lavapipe)
cargo test -p hive-gpu --test gpu_parity_and_render --test glass_compositor --test prefix_sum
```

---

## CLI & GUI Usage Guide

### 1. Interactive Scientific Studio GUI

```bash
# Default launch (opens 01_morse_liquids)
./target/release/particle-hive-rs

# Launch directly with a preset or custom YAML
./target/release/particle-hive-rs gui --preset water_hexagonal_ice
./target/release/particle-hive-rs path/to/config.yml

# Force the interface language (default: auto-detect from the OS locale)
./target/release/particle-hive-rs gui --preset water_hexagonal_ice --lang zh
./target/release/particle-hive-rs gui --preset water_hexagonal_ice --lang en

# Automated headless-style window screenshot & clean exit
./target/release/particle-hive-rs gui --preset water_hexagonal_ice --exit-after-frames 20 --screenshot studio.png

# Ignore (and keep) the interface preferences saved by earlier sessions
./target/release/particle-hive-rs gui --fresh

# Start on a theme and a panel arrangement (`particle-hive-rs themes` lists the 30 themes)
./target/release/particle-hive-rs gui --theme rice_paper --layout bottom-drawer
```

**Keyboard Shortcuts & Viewport Controls** (`F1` shows them in the studio):
- `Space` play / pause · `.` step one pass · `R` reset · `Esc` clear the selection or close an overlay.
- `1`–`8` switch tool (`1` Orbit, `2` Inspect, `3` Attract, `4` Repel, `5` Vortex, `6` Heat, `7` Freeze, `8` Spawn), or click it on the glass tool rail.
- `Ctrl/⌘ K` command palette — fuzzy search over presets, tools, colour modes and actions, in either language.
- `F` fit the camera into the space the panels leave free · `A` auto-rotate (turntable) · `G` follow the selected particle · `[` / `]` hide or show the workbench / inspector · `T` light or dark panels.
- `Ctrl/⌘ O` open YAML · `Ctrl/⌘ S` save YAML · `Ctrl/⌘ Shift S` save a screenshot of the whole studio, glass included.
- **3D viewport**: left-drag orbits, right/middle-drag pans, the wheel zooms; with a brush tool active the wheel sets the brush radius and right-drag orbits. Camera presets glide instead of jumping.
- **Panels** dock to any edge or float: drag the grip on their top edge (double-click it to float or re-dock, right-click for a menu), drag the divider between two panels on one edge, resize from the edge facing the scene, flick one toward an edge to put it away and pull its peek tab to bring it back. The ▦ button holds ready-made arrangements and the tool rail's side. Layout, theme, colours and glass settings are remembered between sessions (`--fresh` ignores them).
- **Themes**: the ◐ button opens *Appearance* — 30 themes on swatch cards, filtered by group, eight accents, light/dark panels, texture and glow strength, a custom three-stop backdrop with any of 13 patterns, and the glass settings.
- **Recording**: the ● button in the dock writes a PNG frame sequence of the scene to a folder you pick; turn it into a video with `ffmpeg -framerate 30 -i frame_%05d.png -vf "pad=ceil(iw/2)*2:ceil(ih/2)*2" -pix_fmt yuv420p out.mp4`.
- **Drag & Drop**: drop any `.yml` / `.yaml` file onto the window to hot-load it.
- **Language**: the **`EN / 中文`** button switches every card, plot and label live; the window title follows.

### 2. Headless CLI Subcommands

```bash
# List all 10 built-in presets
particle-hive-rs presets

# Validate YAML files (including 0ffz/particle-hive scenes, UTF-8 BOM & multilingual comments)
particle-hive-rs validate presets/*.yml custom.yml

# Run headless simulation and export Extended XYZ (OVITO), thermo CSV, summary JSON, and PNG
particle-hive-rs run presets/03_water_hexagonal_ice.yml \
  --steps 1500 --backend gpu --seed 42 \
  --out-xyz water.xyz --xyz-every 100 \
  --out-csv thermo.csv --out-json summary.json \
  --render-png water.png --width 1440 --height 900

# Render a high-res PNG with custom coloring mode & colormap
particle-hive-rs render --preset 07_ionic_nacl_crystal \
  --steps 1500 --bonds --color-mode type --colormap inferno \
  --width 1440 --height 900 --out nacl.png

# Same, on the studio's gradient backdrop, or on any theme's backdrop
particle-hive-rs render --preset 07_ionic_nacl_crystal --steps 1500 --backdrop gradient --out nacl_glow.png
particle-hive-rs render --preset 07_ionic_nacl_crystal --steps 1500 --theme starry_sky --out nacl_stars.png

# List the 30 themes
particle-hive-rs themes

# Run GPU vs CPU benchmarks
particle-hive-rs bench --counts 1000,10000,50000,100000 --steps 300 --backend gpu
particle-hive-rs bench --counts 1000,10000 --steps 100 --backend cpu
```

---

## 10 Built-in Curated Presets

| ID | Dim | Default $`N`$ | Physics & Highlights |
| --- | :---: | ---: | --- |
| `01_morse_liquids` | 2D | 2,048 | Ligand–monomer Morse liquid mixing with `!param` sliders & dynamic bonds |
| `02_ab_dimers` | 2D | 512 | Selective discrete A–B diatomic molecules via steric-shielded Morse attraction |
| `03_water_hexagonal_ice` | 3D | 500 | 5-site TIP5P water (`O + H1/H2 + hidden L1/L2`) annealing into Ice Ih |
| `04_rocksalt_striped` | 2D | 512 | Pretti et al. (2019) fluid → square rocksalt → striped hexagonal phase transition |
| `05_tersoff_covalent` | 2D | 800 | Bond-order simplified Tersoff covalent network with live $`\beta, n, A, B`$ sliders |
| `06_stillinger_weber_3d` | 3D | 512 | True 3-body angular Stillinger–Weber 3D tetrahedral network assembly |
| `07_ionic_nacl_crystal` | 3D | 512 | Charged Na⁺/Cl⁻ screened Yukawa + WCA ionic crystal self-assembly |
| `08_gravity_sedimentation` | 2D | 1,500 | Heavy & light Morse species stratifying under gravity inside soft walls (`BAOAB`) |
| `09_catalytic_reaction` | 2D | 900 | Proximity catalytic reaction `A + C → B + C` alongside `B → A` regeneration |
| `10_benchmark_100k` | 2D | 100,000 | 100,000-particle argon Morse liquid benchmark for GPU spatial-hash throughput |

---

## YAML Configuration Guide (`!param`, Annealing, Reactions & Bonds)

`particle-hive-rs` natively reads all `0ffz/particle-hive` YAML files (both `interactions -> force -> pair` and `interactions -> pair -> force` layouts, `coulomb` aliases, and hex colors) alongside extended multi-stage annealing, pair reactions, and bond rules:

```yaml
name: "Custom Reactive Crystal"
simulation:
  count: 512
  minGridSize: 10.0
  dT: 0.0025
  conversionRate: 50
  maxVelocity: 10.0
  maxForce: 5000.0
  targetVelocity: !param;min=0.5;max=14.0 4.2   # Generates a live UI slider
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
    style: solid             # solid | dashed | glow
    color: "#94a3b8"
    radius: 0.22
```

---

## What changed in v0.3.0

**Liquid glass interface.** `hive-gpu` gains a `GlassCompositor` (`glass.rs`, `shaders/glass.wgsl`, `shaders/glass_downsample.wgsl`): the scene is copied into an 8-level mip chain, and every glass surface of a frame — up to 32 rounded rectangles — is drawn as one instanced quad inside the `egui_wgpu` paint callback, under every egui layer. Shading follows Liquid Glass UI's `engine.ts`: rounded-box SDF, bevel height field and normal, rim bend with RGB split, centre magnify, 32-tap golden-angle frost, top reflection, three inner shading bands, studio rim light and fresnel, warm caustic, rim line, rim mirror of the surroundings, two-layer drop shadow, and the white light of a press. egui keeps drawing all text and controls on top, crisp. The springs are the kit's (`slide` ω 14 ζ 0.75, `hoverX` ω 17 ζ 0.42).

**New features.** Command palette (`Ctrl/⌘ K`) · keyboard shortcut sheet (`F1`) · glass toasts replace the status pill · lens tabs and a glass tool rail with a brush popover · particle inspector card with *Follow* · camera turntable (`A`), follow-the-particle (`G`) and gliding camera presets framed into the free space · live colour legend (species list for *Type*, real data range otherwise) and a *Lock the color range* option · gradient scene backdrop with editable colours (also `render --backdrop gradient`) · PNG frame-sequence recording · NVE energy-drift readout in the status bar · resizable side cards · interface preferences saved between sessions (`--fresh` to ignore) · glass settings: frost, tint, refraction, rim mirror, frost taps, *Reduce transparency*, *Reduce motion* · `Ctrl/⌘ O`, `Ctrl/⌘ S`, `Ctrl/⌘ Shift S`, `F`, `[`, `]` shortcuts.

**Themes, docking and statistics.** `hive-gpu`'s backdrop pass draws `SceneBackground::Styled`: a three-stop gradient, a glow and one of 13 procedural patterns (grid, linen, paper grain, marble, wood, terrazzo, charcoal, stars, candlelight, rain, mist, sunset, blank space), dithered. `hive-app` adds 30 themes (`ui/themes.rs`) with light and dark palettes that every widget reads at run time, glass materials tinted to match, the Appearance tab (`ui/appearance_tab.rs`), the docking geometry and its chrome (`ui/panels.rs`: dock to four edges or float, shared edges with a divider, edge resizing, drop previews, flick-to-hide, peek tabs, layout presets) and camera reframing between free regions (`Camera3D::reframe_region`). `hive-analytics` gains `stats.rs`: blocked standard errors, drift tests, heat capacity, MSD fit and exponent, `g(r)` shells and coordination, `S(q)`, density profiles with a segregation index. The Analytics tab gets a statistics card (copyable as a Markdown table), fit lines and shell markers, `S(q)`, density profiles, $`\psi_6`$/$`q_6`$ over time and quick-jump chips. CLI: `gui --theme / --layout`, `render --theme`, `themes`.

**Fixes.**
- *The Linux package needed glibc 2.43* (it was built on the newest runner), so it would not start on Ubuntu 24.04 LTS and most current distributions; it is now built on Ubuntu 24.04 (glibc ≥ 2.39) and the release workflow checks the requirement.
- *`--fresh` was not fresh:* eframe restored egui's own saved memory (scroll offsets, popups) even with `--fresh`, and automated runs overwrote it; fresh and automated sessions now neither load nor save it.
- *Exported scene PNGs and recordings were off-centre:* the camera is framed into the space the panels leave free, which a picture without panels does not have; exports now re-centre the view.
- *Start-up transients still flattened the thermo plot* on short histories (more than 2 % of the samples); the robust axis now ignores the first quarter of the samples when they are far outside the rest.
- *GPU readback failures panicked* (e.g. after a lost device); they are now logged, and growing the particle buffer for a spawn is skipped instead of losing every particle.
- *Initial overlaps:* the initializer rejected overlaps using only the new particle's radius, so a small particle could spawn inside a large one placed before it; it now uses the larger of the two radii (regression test `hive-core/tests/init_overlap.rs`). Same seeds therefore give different starting configurations than v0.2.
- *Per-frame GPU stalls:* selecting a particle made the renderer read the whole particle buffer back every frame to draw the selection ring; the halo is now drawn by the sphere shader on the GPU, trail snapshots are re-read only when the step changes, and the inspector polls at 20 Hz instead of every frame.
- *Thermo plot ruined by the first sample:* random starts of presets such as `03_water_hexagonal_ice` begin around 10²⁰ in potential energy, flattening every later point; the plot now ignores such start-up spikes (toggleable).
- *Inspector order parameter:* it was looked up by snapshot index in metrics computed on an older snapshot, which is wrong once particles are spawned; it is now looked up by `orig_id`.
- *Colour legend:* it always read `min (0.0) / max (1.0)`; it now shows the live range (or the species for *Type*).
- *Reset:* the velocity histogram and order parameters are refreshed on reset, so a paused reset no longer shows stale distributions.
- *Space key:* no longer toggles twice when a button has keyboard focus.
- CI also runs GPU-free shader validation (naga) and glass/camera unit tests.

---

## License & Acknowledgment

- Licensed under the **MIT License** — see [LICENSE](LICENSE) (Copyright © 2026 FelixJiashengFu).
- The liquid glass shading is ported from [Liquid Glass UI](https://github.com/bilalgursen/liquid-glass) by Bilal Abdullah Gürşen (MIT; [docs](https://liquidglass.onemorethink.dev/docs)) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
- Inspired by [0ffz/particle-hive](https://github.com/0ffz/particle-hive), whose pioneering YAML-driven force-field sandbox design made this Rust + `wgpu` + `egui` implementation possible while preserving full YAML compatibility.
