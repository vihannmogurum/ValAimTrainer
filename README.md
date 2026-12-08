# VAL Aim Trainer (Ultra-Lightweight 1:1 VALORANT Mechanics in Rust)

A standalone Windows desktop tactical aim trainer built in pure Rust (`winit` + `wgpu` DX12/Vulkan + `egui` / `egui_plot` + `glam` + `cpal` / `rtrb` + `rusqlite`), engineered for **1:1 VALORANT mouse feel, 128-tick movement/gunplay, humanized peeks, Aimlabs-grade diagnostics, and ≥ 240 FPS performance on entry-level hardware**.

---

## Key Capabilities

- **1:1 Raw Input & Camera Pipeline:**
  - Consumes raw `WM_INPUT` mouse counts via `DeviceEvent::MouseMotion` with `0.07°` yaw/pitch per count (`cm/360 = (360 × 2.54) / (DPI × Sens × 0.07)`).
  - Locked `103.0°` Horizontal FOV at `16:9` (`70.533°` VFOV) + **0% monitor-distance focal-length zoom scaling** (`tan(fov_zoom / 2) = tan(fov_base / 2) / zoom`).
  - Immediate pre-render delta application + render interpolation (`alpha = accumulator / 0.0078125`) + **hybrid sleep-then-spin FPS limiter** (`Uncapped / 144 / 240 / 300 / 400 FPS`) + `Immediate / Mailbox / Fifo` `PresentMode`, `MSAA`, `Render Scale (75–100%)`, and `Shadows (Off / Simple)`.
- **1:1 VALORANT Crosshair Engine:**
  - Full import/export parser for `0;P;...;A;...;S;...` profile codes with VALORANT's exact implicit defaults for omitted keys, live dynamic movement/firing error expansion, fade-on-firing-error, and integer physical pixel rendering.
- **128-Tick Movement, Hitboxes & Gunplay:**
  - Metric arena (`1.0 unit = 1.0 m`) with `1.64 m` standing eye/head reference trim lines and `1.10 m` crouch trim lines.
  - Natural key-release stop (`~156 ms`) vs opposite-key counter-strafe stop (`~109 ms`) into the `27.5%` accurate deadzone, `70%` bullet tagging slow, and analytical ray-vs-capsule/sphere/AABB hitboxes.
  - Full Vandal, Phantom, Sheriff, and Operator spread, recoil, recovery, ADS/scope zoom, and distance-banded damage (`150 HP Standard`, `100 HP Light`, `One-Tap HS Only`) + live **Blue (Movement) / Orange (Firing) Shooting Error HUD**.
  - Fresnel-rim enemy highlight outlines (**Red / Purple / Yellow**).
- **Humanized Bot Peek FSM & 5 Drill Modes:**
  - Jiggle Peeks (`140–500 ms` rank-scaled), Wide Swings, Shoulder Peeks (`50–90 ms`), Jump Peeks, Counter-Peeks, and 2-Bot Trade Swings + configurable **Peeker's Advantage Latency Buffer (`0–120 ms`)**.
  - **Modes:** `Angle Hold` (`Ascent A Main 10m`, `Ascent Mid Cubby 20m`, `Haven C Long 30m`), `Angle Clear` (Slicing the Pie), `Deadzone Counter-Strafe`, `Micro-Adjust Corridor`, `Open Practice Range`, and **Warmup Playlists**.
- **SQLite Progression, Aimlabs Analytics & 128-Tick Replay:**
  - Persistent SQLite database (`data/progression.db`): 3-stage Placement Calibration, quality-weighted Mastery XP (`Lv. 1–100`), `Iron 1`–`Radiant` (`0–100 RR`), Promotion Trials at major boundaries, and Micro-Adaptive bot tuning.
  - Post-Run Report (`egui_plot`): 5-Pillar Radar Chart, Pace & Choke Detector, Path Efficiency, Flick Direction Error, Click Timing, TTK Histogram (`P50 / P90`), and 2D Silhouette Impact Heatmap.
  - Compact 128-tick Replay Viewer (`< 1.3 MB` per 60s run) with `0.25x / 0.5x / 1.0x` scrubbing, crosshair path trail overlay, and **click-to-jump graph sync**.
- **Zero-Allocation Procedural DSP Audio & `.wav` Overrides:**
  - Lock-free `cpal` + `rtrb` audio mixer with distinct weapon synthesis, crisp metallic headshot ding, body thud, and 1k–5k pitch-escalating multi-kill chimes.

---

## Verified VALORANT Constants (`config/game_config.json`)

Every gameplay constant is centralized in [`config/game_config.json`](config/game_config.json) with explicit units, citation URLs, and verification flags:

| Domain | Constant | Value | Unit | Verified | Citation Source |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Camera | `yaw_deg_per_count` | `0.07` | `deg/count` | `true` | [mouse-sensitivity.com](https://www.mouse-sensitivity.com/updates/updates/valorant-r3246/) |
| Camera | `pitch_deg_per_count` | `0.07` | `deg/count` | `true` | [mouse-sensitivity.com](https://www.mouse-sensitivity.com/updates/updates/valorant-r3246/) |
| Camera | `base_hfov_deg` | `103.0` | `deg` | `true` | [VALORANT Patch 0.49](https://playvalorant.com/en-us/news/game-updates/valorant-patch-notes-0-49/) |
| Sim | `tick_rate_hz` | `128.0` | `Hz` | `true` | [Riot Netcode Blog](https://technology.riotgames.com/news/peeking-valorants-netcode) |
| Agent | `standing_height_m` | `1.80` | `m` | `true` | [VALORANT Wiki](https://valorant.fandom.com/wiki/Agents) |
| Agent | `standing_eye_height_m` | `1.64` | `m` | `true` | [VALORANT Wiki](https://valorant.fandom.com/wiki/Agents) |
| Agent | `crouch_eye_height_m` | `1.10` | `m` | `false` | [VALORANT Movement Wiki](https://valorant.fandom.com/wiki/Movement) |
| Movement | `knife_run_speed_mps` | `6.75` | `m/s` | `true` | [valorant-api.com](https://valorant-api.com/v1/weapons) |
| Movement | `deadzone_speed_ratio` | `0.275` | `ratio` | `true` | [VALORANT Patch 3.0](https://playvalorant.com/en-us/news/game-updates/valorant-patch-notes-3-0/) |
| Movement | `tagging_slow_percent` | `70.0` | `%` | `true` | [VALORANT Patch 1.02](https://playvalorant.com/en-us/news/game-updates/valorant-patch-notes-1-02/) |
| Vandal | Fire Rate / 1st Shot Spread / Speed Mult | `9.75` / `0.25` / `0.80` | `rps`/`deg`/`ratio` | `true` | [valorant-api.com](https://valorant-api.com/v1/weapons) |
| Vandal | Damage (0–50m Head / Body / Leg) | `160` / `40` / `34` | `HP` | `true` | [valorant-api.com](https://valorant-api.com/v1/weapons) |
| Phantom | Fire Rate / 1st Shot Spread / ADS | `11.0` / `0.20` / `1.25x` | `rps`/`deg`/`x` | `true` | [valorant-api.com](https://valorant-api.com/v1/weapons) |
| Phantom | Damage (0–20m / 20–50m) | `156/39/33.15` / `140/35/29.75` | `HP` | `true` | [valorant-api.com](https://valorant-api.com/v1/weapons) |
| Sheriff | Fire Rate / 1st Shot Spread | `4.0` / `0.25` | `rps`/`deg` | `true` | [valorant-api.com](https://valorant-api.com/v1/weapons) |
| Sheriff | Damage (0–30m / 30–50m) | `159/55/46.75` / `145/50/42.5` | `HP` | `true` | [valorant-api.com](https://valorant-api.com/v1/weapons) |
| Operator | Fire Rate / Dual Zoom / Damage | `0.6` / `2.5x & 5.0x` / `255/150/120` | `rps`/`x`/`HP` | `true` | [valorant-api.com](https://valorant-api.com/v1/weapons) |

---

## Installation & Setup Guide

### 1. Prerequisites (Windows 10 / 11 x64)

- **GPU Driver:** DirectX 12 or Vulkan-capable GPU with current drivers.
- **Git:** [Download Git for Windows](https://git-scm.com/download/win) (or install via `winget install Git.Git`).
- **MSVC C++ Build Tools:** Required on Windows for linking Rust binaries and compiling the bundled SQLite engine (`rusqlite`).
  - Install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) and select the **Desktop development with C++** workload (MSVC v143+ toolset and Windows 10/11 SDK).
- **Rust Toolchain (`1.85+`, Rust 2024 edition):**
  - Install via [rustup.rs](https://rustup.rs/) or PowerShell:
    ```powershell
    winget install Rustlang.Rustup
    rustup default stable
    rustc --version
    ```
  - Ensure `rustc --version` reports **1.85.0 or newer**.

### 2. Clone the Repository

```powershell
git clone https://github.com/vihannmogurum/ValAimTrainer.git
cd ValAimTrainer
```

### 3. Build & Launch

> [!IMPORTANT]
> Run the binary from the **repository root** (`ValAimTrainer/`). At startup, the trainer reads [`config/game_config.json`](config/game_config.json), creates/opens `./data/progression.db`, and scans `./assets/overrides/audio/` using paths relative to the working directory.

```powershell
# Build the optimized release binary (thin-LTO, stripped)
cargo build --release

# Launch directly from the repository root
.\target\release\val-aim-trainer.exe

# Or build and run in one command
cargo run --release
```

<details>
<summary>Optional: Verify Tests, Lint Gate & Quick Smoke Launch</summary>

```powershell
# Run clippy lint gate and full unit + zero-allocation test suite
cargo clippy -- -D warnings
cargo test
cargo test --release

# Optional short-lived window/GPU smoke launch (exits cleanly after 30 frames)
cargo run --release -- --smoke-exit-after 30
```

</details>

### 4. Updating to Latest Changes

```powershell
git pull origin main
cargo build --release
```

### Troubleshooting

- **`link.exe` not found / MSVC linker error:** Re-run the Visual Studio Installer and confirm **Desktop development with C++** is checked, then open a new terminal.
- **`Config load error` on startup:** Ensure your terminal's working directory is the cloned `ValAimTrainer` folder containing `config/game_config.json` (avoid moving `val-aim-trainer.exe` on its own without `config/`).
- **Edition `2024` compiler error:** Update Rust via `rustup update stable`.

### Controls
- **Click Viewport:** Capture raw mouse (`Locked` / `Confined`)
- **ESC:** Release mouse & open Pause / Settings / Navigation Menu
- **W / A / S / D:** Move | **Shift:** Walk | **Ctrl:** Crouch | **Space:** Jump
- **1 / 2 / 3 / 4:** Vandal / Phantom / Sheriff / Operator
- **Left Click:** Fire | **Right Click:** ADS / Dual-Zoom Scope (`2.5x` / `5.0x` on Operator) | **R:** Reload
- **F2:** Reset current drill & position | **F3:** Cycle bot movement (`Static` / `Strafe` / `Peeks`)

---

## Custom `.wav` Audio Override Guide

All audio is procedurally synthesized out of the box—no external audio files are required. To customize any sound, drop a standard PCM `.wav` file (mono or stereo; any standard sample rate is resampled automatically) into `./assets/overrides/audio/` using the exact filenames below:

| File Name | Replaces |
| :--- | :--- |
| `vandal.wav` | Vandal gunshot |
| `phantom.wav` | Phantom suppressed gunshot |
| `sheriff.wav` | Sheriff gunshot |
| `operator.wav` | Operator gunshot |
| `hs_ding.wav` | Metallic headshot ding |
| `body_hit.wav` | Body hit thud |
| `kill_1.wav` .. `kill_5.wav` | Multi-kill chimes (1k through 5k+) |
