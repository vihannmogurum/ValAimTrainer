# VAL Aim Trainer — Build & Verification Checklist

## Milestone Status

- [x] **Milestone 0** — Research, `game_config.json` & Stack Compilation Gate
- [x] **Milestone 1** — 1:1 Raw Input, Camera Math & Crosshair Engine
- [x] **Milestone 2** — 128-Tick Movement, Metric Arena, Hitboxes & Gunplay
- [x] **Milestone 3** — Humanized Bot FSM, Peeker's Advantage & 5 Drill Modes
- [x] **Milestone 4** — Progression (SQLite), Aimlabs Analytics & 128-Tick Replay
- [x] **Milestone 5** — Audio Polish, Performance Audit & Packaging

---

## Verified Constant Log (`config/game_config.json`)

| Category | Constant | Value | Unit | Verified | Source |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Camera | `yaw_deg_per_count` | `0.07` | `deg/count` | `true` | mouse-sensitivity.com |
| Camera | `pitch_deg_per_count` | `0.07` | `deg/count` | `true` | mouse-sensitivity.com |
| Camera | `base_hfov_deg` | `103.0` | `deg` | `true` | VALORANT Patch 0.49 |
| Simulation | `tick_rate_hz` | `128.0` | `Hz` | `true` | Riot Netcode Tech Blog |
| Agent | `standing_height_m` | `1.80` | `m` | `true` | VALORANT Wiki / UModel |
| Agent | `standing_eye_height_m` | `1.64` | `m` | `true` | VALORANT Wiki / UModel |
| Movement | `knife_run_speed_mps` | `6.75` | `m/s` | `true` | valorant-api.com |
| Movement | `deadzone_speed_ratio` | `0.275` | `ratio` | `true` | VALORANT Patch 3.0 |
| Movement | `tagging_slow_percent` | `70.0` | `%` | `true` | VALORANT Patch 1.02 |
| Vandal | `fire_rate_rps` / `first_shot_inaccuracy_deg` / `run_speed_multiplier` | `9.75` / `0.25` / `0.80` | `rps`/`deg`/`ratio` | `true` | valorant-api.com |
| Phantom | `fire_rate_rps` / `first_shot_inaccuracy_deg` / `damage` | `11.0` / `0.20` / `156@0-20m, 140@20-50m` | `rps`/`deg`/`HP` | `true` | valorant-api.com |
| Sheriff | `fire_rate_rps` / `first_shot_inaccuracy_deg` / `damage` | `4.0` / `0.25` / `159(159.5 raw)@0-30m, 145@30-50m` | `rps`/`deg`/`HP` | `true` | valorant-api.com |
| Operator | `fire_rate_rps` / `zoom_factor` / `damage` | `0.6` / `2.5x & 5.0x` / `255/150/120` | `rps`/`x`/`HP` | `true` | valorant-api.com |

---

## Gate Execution Log

### Milestone 0 Gate (2026-12-07)
- `cargo check`: PASSED (0 errors)
- `cargo clippy -- -D warnings`: PASSED (0 warnings)
- `cargo test`: PASSED (`2 passed; 0 failed`)
- `cargo run -- --smoke-exit-after 10`: PASSED (exit code `0`)

### Milestone 1 Gate (2026-12-07)
- `cargo check`: PASSED (0 errors)
- `cargo clippy -- -D warnings`: PASSED (0 warnings)
- `cargo test`: PASSED (`8 passed; 0 failed`)
- `cargo run -- --smoke-exit-after 10`: PASSED (exit code `0`)

### Milestone 2 Gate (2026-12-07)
- `cargo check`: PASSED (0 errors)
- `cargo clippy -- -D warnings`: PASSED (0 warnings)
- `cargo test`: PASSED (`13 passed; 0 failed`)
- `cargo run -- --smoke-exit-after 10`: PASSED (exit code `0`)

### Milestone 3 Gate (2026-12-07)
- `cargo check`: PASSED (0 errors)
- `cargo clippy -- -D warnings`: PASSED (0 warnings)
- `cargo test`: PASSED (`16 unit + 1 integration = 17 passed; 0 failed`)
- `cargo test --release`: PASSED (`16 unit + 1 zero-alloc 10,000-tick integration = 17 passed; 0 failed`)
- `cargo run -- --smoke-exit-after 10`: PASSED (exit code `0`)

### Milestone 4 Gate (2026-12-07)
- `cargo check`: PASSED (0 errors)
- `cargo clippy -- -D warnings`: PASSED (0 warnings)
- `cargo test`: PASSED (`18 unit + 1 zero-alloc integration = 19 passed; 0 failed`)
- `cargo run -- --smoke-exit-after 10`: PASSED (exit code `0`)

### Milestone 5 Gate (2026-12-07)
- `cargo clippy -- -D warnings`: PASSED (0 warnings)
- `cargo test`: PASSED (`21 unit + 1 zero-alloc integration = 22 passed; 0 failed`)
- `cargo test --release`: PASSED (`21 unit + 1 zero-alloc integration = 22 passed; 0 failed`)
- `cargo build --release`: PASSED (`target/release/val-aim-trainer.exe` = `13.80 MB` / `14,467,072 bytes`, budget `<= 25 MB`)
- Cold launch to first rendered frame (`--smoke-exit-after 1`): `617 ms` (budget `< 1,000 ms`)
- 30-frame release GPU smoke test (`--smoke-exit-after 30`): `1,677 ms`, exit code `0`
- Static hygiene scan across `src/`: 0 `todo!()`, 0 `unimplemented!()`, 0 `TODO`, 0 non-test `.unwrap()` / `.expect()`

---

## v2 Overhaul Checklist & Verification (Fix 1 – Fix 6)

- [x] **Fix 1 — Swapchain Minimize / Resize Stability (`wgpu 30.0.2`)**
  - `SurfaceGuardState` (`src/render/mod.rs`) blocks `surface.configure` and rendering on zero-size (`0x0`) / minimized windows (`is_minimized() == Some(true)`), presenting/dropping `SurfaceTexture` (`queue.present(output_frame)`) before calling `surface.configure` on `Suboptimal`, and dropping old `wgpu::Surface` before recreating after `SurfaceError::Lost`.
  - Unit test: `render::tests::zero_size_resize_disables_surface_and_restore_reenables` PASSED.
  - GPU stress smoke test (`val-aim-trainer.exe --smoke-minimize-cycles 5 --smoke-exit-after 40`): PASSED (`exit code 0`, `1,870 ms` across 5 full minimize/resize/restore cycles).

- [x] **Fix 2 — Embedded Default `egui` Fonts (`0.38.0`)**
  - Enabled `egui = { version = "0.38.0", features = ["default_fonts"] }` (`Cargo.toml`, resolved `epaint_default_fonts v0.38.0` in `Cargo.lock`) to eliminate `□□□□` missing glyphs.
  - Unit test: `ui::tests::egui_default_fonts_are_embedded_for_all_families` PASSED (`Proportional` & `Monospace` non-empty glyphs).

- [x] **Fix 3 — Explicit `AppScreen` State Machine & Tactical UI Flow**
  - Implemented `AppScreen::{MainMenu, ActiveDrill, Paused, PostRunReport, Replay}` (`src/ui/mod.rs`, `src/main.rs`) with startup `MainMenu` (cursor unlocked), distraction-free `ActiveDrill` HUD, centered `Esc` pause modal, and integrated `PostRunReport` + 128-tick `Replay` (`Play Again` / `Main Menu` buttons).
  - Unit test: `ui::tests::app_screen_transitions_and_cursor_policies_match_spec` PASSED.

- [x] **Fix 4 — Mode-Gated Player Movement Rules (`MovementPolicy`)**
  - Added `MovementPolicy::{Locked { allow_crouch }, BoundedStrafe, FreeArena}` (`src/sim/movement.rs`, `src/sim/scenarios.rs`), defaulting `Angle Hold` and Calibration Stage 1 to `Locked { allow_crouch: true }` with `"Allow Free Movement"` option (`OFF` default).
  - Unit tests: `sim::movement::tests::movement_policy_locked_prevents_all_wasd_translation_while_bounded_strafes_clamp` and `sim::scenarios::tests::angle_hold_locks_movement_by_default_while_deadzone_and_angle_clear_move` PASSED.

- [x] **Fix 5 — 1:1 VALORANT Bot Proportions, Hitbox Parity & Arena Framing**
  - Unified visual & shootable humanoid pose in `AgentHitboxSpec::articulated_layout` + `OrientedBoxPart` (`src/sim/hitbox.rs`, `src/render/mod.rs`, `config/game_config.json`): `1.80 m` height, `1.64 m` head (`r = 0.11 m`), `1.48–1.53 m` neck, `0.48 m`-wide shoulders + upper torso (`1.12–1.48 m`), pelvis (`0.88–1.12 m`), and stride-animated limbs (`0.00–0.88 m`, synced into 16-byte `ReplayBotState`).
  - Removed spawn-blocking foreground cover in `Angle Hold`; added selectable `12m / 18m (default) / 25m / 30m` distances, `1.05 m` crouch crates, `2.4 m` peeking cubby walls, and `y = 1.64 m` background reference trim (`src/sim/scenarios.rs`, `src/render/scene.wgsl`).

- [x] **Fix 6 — Lightweight Procedural FPP Weapon Viewmodels**
  - Added dedicated depth-cleared `viewmodel_3d_pass` (`LoadOp::Load` color + `LoadOp::Clear(1.0)` depth) at `~68°` horizontal FOV (`viewmodel_projection_matrix` in `src/render/mod.rs`), static 12-sided `cylinder_mesh` + `box_mesh` geometry for `Vandal`, `Phantom`, `Sheriff`, and `Operator`, Show/Hide + Left/Right-Hand Settings toggles, recoil kick/pitch recovery, 2-frame muzzle flash, locked zero sway, ADS slide-in, and scoped Operator auto-hide under the 2D scope overlay.
  - Unit tests: `sim::weapons::tests::viewmodel_anim_tracks_kick_flash_locked_sway_and_sniper_hide` and `render::tests::viewmodel_builds_all_four_weapons_and_hides_when_scoped` PASSED.

### v2 Final Verification Gate (2026-12-07)
- `cargo clippy -- -D warnings`: PASSED (`0` warnings)
- `cargo test`: PASSED (`28` lib unit tests + `1` zero-alloc integration test = `29` passed; `0` failed)
- `cargo test --release`: PASSED (`28` lib unit tests + `1` zero-alloc 10,000-tick integration test = `29` passed; `0` failed)
- `cargo build --release`: PASSED (`target/release/val-aim-trainer.exe` = `14.54 MB` / `15,243,264` bytes, budget `<= 25 MB`)
- Release smoke checks (`--smoke-exit-after 1` = `1,899 ms`, `--smoke-exit-after 30` = `752 ms`, `--smoke-minimize-cycles 5 --smoke-exit-after 40` = `1,870 ms`): PASSED (`exit code 0`)
- Static hygiene scan (`src/`): `0` `todo!()`, `0` `unimplemented!()`, `0` `TODO`, `0` non-test `.unwrap()` / `.expect()`

---

## v3 Complete Upgrade Checklist & Verification (Sections 1 – 7)

- [x] **Section 1 — UI Redesign (Zero Overlap / Bleed-Through)**
  - Added dedicated opaque `AppScreen::Settings` (`SettingsTab::{ControlsSens, Crosshair, VideoVisuals, Audio}`) with zero drill/weapon/armor controls and return-screen navigation, dedicated `AppScreen::Career` (`draw_career_screen`), and uncluttered 3-column `AppScreen::MainMenu` (`draw_main_menu`) separating top bar (rank/RR/level + Career/Settings/Quit), left rail (Modes + `BotQuota(30/50/100)` + `Timed(30/60)`/`Endless`), center card (Weapon/Armor/`BotMovementMode`/Tier/Distance/Latency), and right card (Live Personal Best + `START DRILL`).
  - Unit tests: `ui::tests::app_screen_transitions_and_cursor_policies_match_spec` and `ui::tests::egui_default_fonts_are_embedded_for_all_families` PASSED.

- [x] **Section 2 — 1:1 VALORANT Operator & Bolt Audio**
  - Implemented `0.6 RPS` (`1.667 s`) Operator bolt cycle in `WeaponController` (`src/sim/weapons.rs`) with `2.5x`/`5.0x` zoom, momentary `0.30 s` unscope kick + `Auto-Rescope` (`ON` default), optional `Hold-to-Scope`, `Infinite Ammo in Drills` (`ON` default; `3.7 s` reload when `OFF`), Bolt-Cycle / Ready HUD bar (`src/ui/mod.rs`), and 3-stage procedural `SoundClipId::OperatorBolt` (`+0.28s` click, `+0.44s` pull/brass, `+0.82s` lock; optional `operator_bolt.wav` override in `src/audio/mod.rs`).
  - Unit tests: `sim::weapons::tests::operator_1_to_1_bolt_cycle_auto_rescope_and_manual_rescope_work` and `audio::tests::procedural_dsp_clips_are_finite_and_bounded` PASSED.

- [x] **Section 3 — Finite Drills (`DrillGoal`) & Aimlabs Live Scoring**
  - Added `DrillGoal::{BotQuota(u32), Timed(u32), Endless}` in `src/sim/scenarios.rs` (`BotQuota(50)` default) with auto-finish on quota completion or `0.00 s`, Aimlabs-style live scoring (`+1000` kill, `+500` headshot, `+300` clean deadzone, `0..600` TTK bonus, `1.0 + min(streak, 10) * 0.05` streak multiplier, `-150`/`-250` miss penalties floored at `0`, final `raw_score * (0.5 + 0.5 * acc)`), top combat HUD counter (`src/ui/mod.rs`), and instant `R`/`F2` restart (`src/main.rs`).
  - Unit test: `sim::scenarios::tests::bot_quota_auto_completes_and_aimlabs_scoring_penalizes_misses` PASSED.

- [x] **Section 4 — Progression, RR & Career Screen**
  - Auto-transitions completed drills to `AppScreen::PostRunReport` (`src/ui/analytics_ui.rs`) featuring Hero score + `NEW PB!` badge, Flick Error / Click Timing / P50 & P90 TTK, RR Delta (`-15..+30 RR`), Quality-Weighted Mastery XP, 5 Pillars, and 3 report tabs (`ReportTab::{Charts, Heatmap, Replay}`), plus `AppScreen::Career` backed by `(drill, goal, bot_mode)` SQLite migrations (`ProgressionDb::record_scored_run`, `personal_best_for_mode`, `career_overview` in `src/progression/mod.rs`).
  - Unit tests: `analytics::tests::path_efficiency_click_timing_and_replay_footprint_meet_budget` and `progression::tests::scored_run_tracks_rr_pillars_and_career_pb_by_goal_and_bot_mode` PASSED.

- [x] **Section 5 — Bot Movement Toggle (`BotMovementMode`)**
  - Implemented `BotMovementMode::{Static, Strafe, HumanizedPeeks}` and `BotPhase::OpenStrafe` (`5.4 m/s` max speed, `46 m/s^2` counter-strafe reversals, tier-scaled `300–900 ms` windows, boundary clamping) in `src/sim/bot_ai.rs`, selectable in Main Menu, Pause Modal, and live via `F3` (`src/main.rs`).
  - Unit test: `sim::bot_ai::tests::bot_movement_modes_static_strafe_and_peeks_behave_cleanly` PASSED.

- [x] **Section 6 — Polished 128 Hz Movement**
  - Hardened `RawInputReader` (`src/input/mod.rs`) with 1-tick sub-frame tap latch, `clear_held_inputs()` on `WindowEvent::Focused(false)`, key-repeat filtering, Neutral SOCD (`A+D = 0`), diagonal vector normalization (`5.400 m/s`), `<0.05 m/s` release snap-to-zero, and calibrated braking constants (`config/game_config.json`, `src/sim/movement.rs`) matching VALORANT release/counter-strafe deadzone windows (`105–120 ms` release DZ, `150–160 ms` release stop, `85–98 ms` CS DZ, `100–112 ms` CS zero-cross, `45–65 ms` reversal dwell).
  - Unit tests: `input::tests::sub_tick_tap_latch_and_focus_loss_clear_work_cleanly` and `sim::movement::tests::natural_release_and_counter_strafe_deadzone_timings_match_valorant` PASSED.

- [x] **Section 7 — 1:1 VALORANT Movement Error Model**
  - Configured per-weapon `deadzone_speed_ratio` (`27.5%` Vandal/Phantom/Sheriff; `15.0%` Operator) and exact movement-error tiers (`CrouchMove` / `Walk` / `Run` / `Air`: Vandal/Phantom `0.80/2.00/5.00/10.00°`, Sheriff `0.40/1.20/3.00/8.00°`, Operator `7.50/10.00/15.00/20.00°`) in `config/game_config.json`, `src/config/mod.rs`, and `src/sim/weapons.rs` with 3D dispersion cone ray rotation, `ShotDiagnosticRecord::player_speed_ratio`, toggleable live velocity/deadzone pill (`GraphicsSettings::show_velocity_pill`), and Settings crosshair error preview (`CrosshairErrorState`, `render_crosshair` in `src/crosshair/mod.rs`).
  - Unit tests: `config::tests::loads_and_validates_repo_game_config` and `sim::weapons::tests::movement_error_bands_and_spread_cone_match_valorant_spec` PASSED.

### v3 Final Verification Gate (2026-12-07)
- `cargo clippy -- -D warnings`: PASSED (`0` warnings)
- `cargo test`: PASSED (`34` lib unit tests + `1` zero-alloc integration test = `35` passed; `0` failed)
- `cargo test --release`: PASSED (`34` lib unit tests + `1` zero-alloc 10,000-tick integration test = `35` passed; `0` failed)
- `cargo build --release`: PASSED (`target/release/val-aim-trainer.exe` = `14.57 MB` / `15,278,592` bytes, budget `<= 25 MB`)
- Release smoke checks (`--smoke-exit-after 1` = `1,768 ms`, `--smoke-exit-after 30` = `793 ms`, `--smoke-minimize-cycles 5 --smoke-exit-after 40` = `2,020 ms`): PASSED (`exit code 0`)
- Static hygiene scan across `src/`: `0` `todo!()`, `0` `unimplemented!()`, `0` `TODO`, `0` non-test `.unwrap()` / `.expect()`

---

## v4 Final Polish Checklist & Verification (Movement Calibration, Minimalist UI & Animations)

- [x] **Section 1 — 1:1 VALORANT Movement Speed & Physics (`config/game_config.json`, `src/sim/movement.rs`, `src/sim/weapons.rs`, `src/sim/bot_ai.rs`)**
  - Fixed `ads_run_speed_multiplier` (`0.608` rifle = `4.104 m/s`, `0.5472` Operator = `3.694 m/s`) and separated hipfire deadzone baseline (`hipfire_run_speed_multiplier` -> `1.485 m/s` rifle / `0.770 m/s` Operator even while scoped/ADS).
  - Updated `walk_speed_ratio_of_run = 0.550` (`2.970 m/s` rifle / `2.822 m/s` Op), `crouch_speed_ratio_of_run = 0.440` (`2.376 m/s` rifle / `2.257 m/s` Op), and Patch 9.10 rifle movement errors (`walk_error_deg = 3.00°`, `run_error_deg = 6.00°`, `crouch_move_error_deg = 0.80°`).
  - Calibrated 128 Hz ground acceleration & braking curves (`ground_accel_per_sec = 44.0`, `friction_decay_per_sec = 0.5`, `release_brake_per_sec = 7.0`, `counter_strafe_extra_brake_per_sec = 2.4`), `~130 ms` cubic smoothstep crouch eye transition (`1.64 m` ↔ `1.10 m`), and matching `5.40 m/s` + `44.0` / `50.76 m/s²` acceleration/reversal physics for strafing/peeking bots.
  - Unit tests: `sim::movement::tests::natural_release_and_counter_strafe_deadzone_timings_match_valorant` and `sim::weapons::tests::movement_error_bands_and_spread_cone_match_valorant_spec` PASSED.

- [x] **Section 2 — Minimalist Modern 60-30-10 UI Redesign (`src/ui/mod.rs`, `src/ui/analytics_ui.rs`, `src/progression/mod.rs`, `src/main.rs`)**
  - Implemented global 60-30-10 dark tactical styling (`rgba(11,14,20,232)` scrim, `#131720` cards, `1px` `#222938` borders, `8px` radius, `#1C2332`/`#3A465C` selection with `#FF4655` reserved strictly for `START DRILL` / `PLAY AGAIN` / `Resume Drill`, active underline/accent bars, and RR progress fill).
  - Built 52px top navigation bar (`VALTRAIN` · `PLAY | PLAYLISTS | CAREER | SETTINGS` · clickable Rank Pill · `Quit`), airy 2-pane `PLAY` workspace (`980px` max width, 5 `60px` mode cards with cached `ProgressionDb::best_scores_all_drills` PBs, equal-width single-line segmented selectors with zero `ui.horizontal_wrapped`, `TIER` + `DISTANCE` dropdowns, collapsible `Advanced Options` drawer), dedicated `AppScreen::Playlists` view for playlists/calibration/trials, `320px` `PAUSE` modal, and translucent top-center HUD pill with tabular numerals.

- [x] **Section 3 — Subtle Zero-Allocation UI & HUD Animations (`src/ui/mod.rs`, `src/ui/analytics_ui.rs`, `src/sim/scenarios.rs`)**
  - Added `140 ms` sliding `2px` `#FF4655` top-nav underline, `90 ms` hover/active fill & border tint interpolation, `140 ms` `Advanced Options` drawer reveal, `120 ms` `6px` fade/slide-in transitions across menus/modals, `140 ms` rolling live HUD `SCORE` counter, fixed-capacity `[ScorePopup; 8]` floating score popups (`+1,850 HS`, `-150 MISS`), `80 ms` hitmarker & kill-emblem scale-pop, `LiveScoreState` unit test coverage, and `0.45 s` ease-out RR progress bar interpolation (`rr_before` → `rr_after`) in `PostRunReport`.
  - Unit tests: `sim::scenarios::tests::live_score_state_updates_cleanly_on_kills_and_misses` and `ui::tests::app_screen_transitions_and_cursor_policies_match_spec` PASSED.

### v4 Final Verification Gate (2026-12-07)
- `cargo clippy -- -D warnings`: PASSED (`0` warnings)
- `cargo test`: PASSED (`35` lib unit tests + `1` zero-alloc integration test = `36` passed; `0` failed)
- `cargo test --release`: PASSED (`35` lib unit tests + `1` zero-alloc 10,000-tick integration test = `36` passed; `0` failed)
- `cargo build --release`: PASSED (`target/release/val-aim-trainer.exe` = `14.67 MB` / `15,383,040` bytes, budget `<= 25 MB`)
- Release smoke checks (`--smoke-exit-after 1` = `2,005 ms`, `--smoke-exit-after 30` = `808 ms`, `--smoke-minimize-cycles 5 --smoke-exit-after 40` = `1,926 ms`): PASSED (`exit code 0`)
- Static hygiene scan across `src/`: `0` `ui.horizontal_wrapped(...)` calls, `0` `todo!()`, `0` `unimplemented!()`, `0` `TODO`, `0` non-test `.unwrap()` / `.expect()`

---

## v5 Feature & Polish Checklist & Verification

- [x] **Section 1 — Cross-Device DPI Sensitivity Converter (`src/input/mod.rs`, `src/ui/mod.rs`, `src/main.rs`)**
  - Added `CrossDeviceDpiConfig` (`val_sens`, `main_mouse_dpi`, `use_different_mouse`, `current_mouse_dpi`) with exact eDPI conversion (`edpi / current_mouse_dpi`) synced into `SensitivityMapper`, plus `Settings -> Controls` UI with quick DPI presets (`400..3200`) and live `Converted Sens · Exact cm/360 Match` pill.
  - Unit test: `input::tests::cross_device_dpi_converter_preserves_exact_edpi_and_cm_per_360` PASSED.

- [x] **Section 2 — Crisp Vector Weapon Silhouette Icons (`src/ui/mod.rs`)**
  - Implemented zero-allocation `theme::draw_weapon_silhouette` and `theme::draw_headshot_icon` for `Vandal`, `Phantom`, `Sheriff`, and `Operator`, placed in the bottom-right weapon card (`96x30px` alongside `ammo / mag_size` or `ammo / INF`), top-right kill feed (`38x14px` + HS icon), and `PLAY` weapon selector.

- [x] **Section 3 — Reload Animation, Subtle Camera Shake & Audio (`src/sim/weapons.rs`, `src/audio/mod.rs`, `src/input/mod.rs`, `src/main.rs`)**
  - Rebound `R` strictly to Reload (keeping `F2` exclusively for Restart) with tactile reload + instant cancel-to-shoot when Infinite Ammo is enabled, 4-stage procedural viewmodel reload (`0.00-0.22` tilt/mag drop, `0.22-0.58` insert/slap, `0.58-0.82` bolt/cylinder rack, `0.82-1.00` settle), damped-spring `CameraShake` (`<= 0.70°`, `~110 ms` decay, visual-only via `view_matrix_with_shake`, toggleable in `Settings -> Video`), and procedural Foley clips (`ReloadMagOut`, `ReloadMagIn`, `ReloadBoltRack`).
  - Unit test: `sim::weapons::tests::reload_state_animates_progress_triggers_bounded_shake_and_restores_mag` PASSED.

- [x] **Section 4 — Upgraded Low-Poly FPP Gun Models (`src/render/mod.rs`)**
  - Connected all receiver, handguard, front gas block/iron sight, barrel, stock, and grip coordinates with zero floating gaps, applied multi-tone vertex colors (`#252A34`, `#161920`, `#5C6678`, `#FF4655`/`#38BDF8` trim), and split meshes into `VmPartRole::{Body, Magazine, Bolt, Cylinder}` sub-transforms animated during reload.
  - Unit test: `render::tests::viewmodel_builds_all_four_weapons_and_hides_when_scoped` PASSED.

- [x] **Section 5 — Aimlabs-Style Gridshot Mode (`src/sim/scenarios.rs`, `src/render/mod.rs`, `src/audio/mod.rs`, `src/analytics/mod.rs`, `src/ui/mod.rs`)**
  - Added `DrillKind::Gridshot(GridshotVariant::{Speed, Ultimate, Precision})` with 3 simultaneous non-overlapping spheres at `10 m`, instant 1-tap destruction with zero spread/cooldown lock, smart respawn never repeating the just-clicked cell, `60 ms` pop flash rings, escalating streak-pitched `SoundClipId::GridshotPop`, calibrated Aimlabs Gridshot scoring, and `Speed-Biased / Precision-Biased / Balanced` readout in `PostRunReport`.
  - Unit test: `sim::scenarios::tests::gridshot_1000_pops_maintain_3_unique_spheres_never_repeat_cell_and_finish` PASSED.

### v5 Verification Gate (2026-12-08)
- `cargo check`: PASSED (`0` errors)
- `cargo clippy -- -D warnings`: PASSED (`0` warnings)
- `cargo test`: PASSED (`38` lib unit tests + `1` zero-alloc integration test `ten_thousand_sim_ticks_perform_zero_heap_allocations` = `39` passed; `0` failed)
- Static hygiene scan across `src/`: `0` `ui.horizontal_wrapped(...)` calls, `0` `todo!()`, `0` `unimplemented!()`, `0` `TODO`, `0` non-test `.unwrap()` / `.expect()`
- `cargo build --release`: Compiled `val-aim-trainer` cleanly, blocked only on overwriting `target\release\val-aim-trainer.exe` (`os error 5: Access is denied` — an existing `val-aim-trainer.exe` process is currently running). Close the running instance and run `cargo build --release` to update the release binary.

---

## v7 Overhaul Checklist & Verification (3-Weapon Roster, Zero Stationary Error, Bolt Anims, Hitbox Buff, Instant Stop, HUD Scaling & Reaver Karambit)

- [x] **Section 1 — Streamlined 3-Weapon Roster & Zero Stationary Firing Error (`config/game_config.json`, `src/config/mod.rs`, `src/sim/weapons.rs`, `src/sim/scenarios.rs`)**
  - Replaced legacy rifles/sidearm with `[ Rifle | AWP | Scout ]` (`Rifle` semi-auto Guardian-style `0.18 s` cycle `195/65/49` dmg `5.40/4.10 m/s`, `AWP` `1.35 s` cycle `255/150/120` dmg `2.5x/5.0x` `5.13/3.69 m/s`, `Scout` `0.75 s` cycle `202/101/85` dmg `2.5x` `5.80/4.90 m/s`, `0.15°` hipfire / `0.00°` scoped) + `Karambit` (`150/75/50` dmg, `6.75 m/s`).
  - Eliminated stationary phantom error (`movement_error_deg = 0.0` at `speed <= deadzone_speed && grounded`; `firing_error_deg = 0.0` on paced shots and scoped snipers; Shooting Error HUD renders zero orange/blue error bars on clean stationary shots and orange bar on hipfire no-scope AWP).
  - Unit test: `sim::weapons::tests::stationary_paced_shots_produce_exact_zero_error_across_all_weapons` PASSED.

- [x] **Section 2 — Visible AWP & Scout Bolt-Action Anims & Audio (`src/sim/weapons.rs`, `src/render/mod.rs`, `src/crosshair/mod.rs`, `src/audio/mod.rs`)**
  - Added normalized `bolt_progress` (`1.35 s` AWP / `0.75 s` Scout), smooth 2D scope overlay unscope window (`t = 0.12 -> 0.84`), 3-stage procedural bolt viewmodel animation (`+6°` kick, `+14°` inward cant, `+65°` bolt handle lift, `+0.14` backward slide, smooth cubic settle), upgraded sleek Scout procedural mesh (fluted barrel, compact `2.5x` scope, skeletonized stock), and `SoundClipId::{AwpBolt, ScoutBolt}`.
  - Unit test: `sim::weapons::tests::awp_and_scout_bolt_cycles_quick_switch_and_karambit_pullout_work` PASSED.

- [x] **Section 3 — Competitive Buffed Hitboxes & Priority (`config/game_config.json`, `src/sim/hitbox.rs`, `src/render/mod.rs`)**
  - Calibrated agent proportions (`1.86 m` standing, `1.66 m` eye/head center, `0.145 m` visual head radius vs `0.168 m` head hitbox radius, `y = 1.44..1.54 m` neck capsule bridge, `0.54 x 0.28 m` visual / `0.58 x 0.32 m` torso hitbox, `0.13 m` leg & `0.11 m` arm radii) with strict `Head > Neck|Torso > Limb` single-bot priority.
  - Unit test: `sim::hitbox::tests::buffed_hitbox_edges_neck_bridge_and_head_priority_register_cleanly` PASSED.

- [x] **Section 4 — Instant Crisp Stop (`src/sim/movement.rs`)**
  - Grounded neutral input (key release or `A+D` Neutral SOCD) snaps horizontal velocity to `0.0 m/s` in 1 tick; opposite direction reversal (`D -> A`) immediately zeroes opposing momentum without slide while preserving full running inaccuracy above deadzone.
  - Unit test: `sim::movement::tests::instant_stop_counter_strafe_crouch_and_karambit_speeds_match_spec` PASSED.

- [x] **Section 5 — Competitive HUD Scaling (`src/ui/mod.rs`, `src/main.rs`)**
  - Implemented `compute_hud_scale` (`(viewport_height / 1080.0).clamp(0.85, 1.50) * hud_scale_mult`, default `1.15`, adjustable `0.80x..=1.50x` in `Settings -> Video`) scaling top score bar, bottom-right `[1]`/`[3]` weapon card & slot pills, Shooting Error graph + legend, Kill Feed, Deadzone bar, and Kill Emblem cleanly.

- [x] **Section 6 — Tactical Slots (`1`/`3`/`Q`), Reaver Karambit & SQLite Compatibility (`src/input/mod.rs`, `src/render/mod.rs`, `src/audio/mod.rs`, `src/progression/mod.rs`)**
  - Bound `1` (Primary), `3` (Karambit), `Q` (Quick-Switch `1 <-> 3`), left `2` unassigned; baked low-poly Reaver Karambit GPU mesh (hollow octagonal finger ring pivot at `[0,0,0]`, obsidian grip/talon blade, silver bevel edge, glowing violet runes) with `0.55 s` 360° pullout spin, `0.32 s` zero-penalty slash, `KarambitDraw`/`KarambitSlash` DSP audio, and HUD vector silhouette.
  - Migrated and mapped legacy SQLite weapon names (`"Vandal" | "Phantom" | "Sheriff" -> "Rifle"`, `"Operator" -> "AWP"`) safely in `ProgressionDb::init_schema`, `recent_runs`, and `weapon_masteries`.
  - Unit tests: `input::tests::tactical_slot_keybinds_support_1_3_q_and_ignore_2` and `progression::tests::legacy_sqlite_weapon_strings_migrate_cleanly_to_rifle_and_awp` PASSED.

### v7 Verification Gate (2026-12-08)
- `cargo check --all-targets`: PASSED (`1.91 s`, `0` warnings)
- `cargo clippy --all-targets -- -D warnings`: PASSED (`4.03 s`, `0` warnings)
- `cargo test`: PASSED (`44` lib unit tests + `1` zero-alloc integration test `ten_thousand_sim_ticks_perform_zero_heap_allocations` = `45` passed; `0` failed, `0` skipped)
- `cargo test --release`: PASSED (`44` lib unit tests + `1` zero-alloc integration test = `45` passed; `0` failed, `0` skipped)
- Static hygiene scan across `src/`: `0` `todo!()`, `0` `unimplemented!()`, `0` `TODO`, `0` `ui.horizontal_wrapped(...)` calls, `0` `.unwrap(` calls
