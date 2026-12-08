use glam::{Mat4, Vec3};
use winit::event::{ElementState, KeyEvent, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::config::CameraConfig;

/// User sensitivity & mouse feel configuration.
#[derive(Debug, Clone)]
pub struct SensitivitySettings {
    pub in_game_sens: f64,
    pub dpi: u32,
    pub ads_multiplier: f64,
    pub scoped_multiplier: f64,
    pub y_invert: bool,
}

/// Cross-device DPI converter keeping physical `cm/360` identical across mice/laptops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossDeviceDpiConfig {
    pub val_sens: f32,
    pub main_mouse_dpi: u32,
    pub use_different_mouse: bool,
    pub current_mouse_dpi: u32,
}

impl Default for CrossDeviceDpiConfig {
    fn default() -> Self {
        Self {
            val_sens: 0.410,
            main_mouse_dpi: 800,
            use_different_mouse: false,
            current_mouse_dpi: 1600,
        }
    }
}

impl CrossDeviceDpiConfig {
    #[must_use]
    pub fn edpi(&self) -> f32 {
        self.val_sens * self.main_mouse_dpi.max(1) as f32
    }

    #[must_use]
    pub fn active_dpi(&self) -> u32 {
        if self.use_different_mouse && self.current_mouse_dpi > 0 {
            self.current_mouse_dpi
        } else {
            self.main_mouse_dpi.max(1)
        }
    }

    #[must_use]
    pub fn effective_sens(&self) -> f32 {
        if self.use_different_mouse && self.current_mouse_dpi > 0 {
            self.edpi() / self.current_mouse_dpi as f32
        } else {
            self.val_sens
        }
    }

    pub fn sync_to_settings(&self, settings: &mut SensitivitySettings) {
        settings.in_game_sens = f64::from(self.effective_sens());
        settings.dpi = self.active_dpi();
    }
}

impl Default for SensitivitySettings {
    fn default() -> Self {
        Self {
            in_game_sens: 0.410,
            dpi: 800,
            ads_multiplier: 1.000,
            scoped_multiplier: 1.000,
            y_invert: false,
        }
    }
}

/// Converts raw integer mouse counts (`WM_INPUT` via `DeviceEvent::MouseMotion`)
/// into VALORANT-accurate yaw/pitch angle deltas and focal-length-scaled zoom angles.
#[derive(Debug, Clone)]
pub struct SensitivityMapper {
    pub yaw_deg_per_count: f64,
    pub pitch_deg_per_count: f64,
    pub base_hfov_deg: f64,
    pub reference_aspect: f64,
    pub settings: SensitivitySettings,
}

impl SensitivityMapper {
    #[must_use]
    pub fn from_config(camera: &CameraConfig, settings: SensitivitySettings) -> Self {
        Self {
            yaw_deg_per_count: camera.yaw_deg_per_count.value,
            pitch_deg_per_count: camera.pitch_deg_per_count.value,
            base_hfov_deg: camera.base_hfov_deg.value,
            reference_aspect: camera.reference_aspect_ratio.value,
            settings,
        }
    }

    /// Exact VALORANT `cm/360` formula:
    /// `cm/360 = (360.0 * 2.54) / (DPI * InGameSens * 0.07)`
    #[must_use]
    pub fn cm_per_360(&self) -> f64 {
        let denom =
            f64::from(self.settings.dpi.max(1)) * self.settings.in_game_sens * self.yaw_deg_per_count;
        if denom <= f64::EPSILON {
            return f64::INFINITY;
        }
        (360.0 * 2.54) / denom
    }

    /// Returns the base 16:9 vertical FOV in degrees (`70.533°` for `103.0°` HFOV at 16:9).
    #[must_use]
    pub fn base_vfov_deg(&self) -> f64 {
        let half_hfov_rad = (self.base_hfov_deg * 0.5).to_radians();
        let half_vfov_rad = (half_hfov_rad.tan() / self.reference_aspect).atan();
        (2.0 * half_vfov_rad).to_degrees()
    }

    /// Computes focal-length-scaled vertical FOV in degrees for a given zoom factor (`1.0` = hipfire).
    /// Formula: `tan(fov_zoomed / 2) = tan(fov_base / 2) / zoom_factor`.
    #[must_use]
    pub fn zoomed_vfov_deg(&self, zoom_factor: f64, viewport_aspect: f64) -> f64 {
        let z = zoom_factor.max(1.0);
        let half_vfov_base_tan = if viewport_aspect >= self.reference_aspect {
            (self.base_vfov_deg() * 0.5).to_radians().tan()
        } else {
            (self.base_hfov_deg * 0.5).to_radians().tan() / viewport_aspect.max(0.5)
        };
        let half_vfov_zoomed = (half_vfov_base_tan / z).atan();
        (2.0 * half_vfov_zoomed).to_degrees()
    }

    /// Computes horizontal FOV in degrees for the active viewport aspect and zoom factor.
    #[must_use]
    pub fn effective_hfov_deg(&self, zoom_factor: f64, viewport_aspect: f64) -> f64 {
        let vfov_rad = self
            .zoomed_vfov_deg(zoom_factor, viewport_aspect)
            .to_radians();
        let half_hfov = ((vfov_rad * 0.5).tan() * viewport_aspect.max(0.5)).atan();
        (2.0 * half_hfov).to_degrees()
    }

    /// Effective sensitivity multiplier for hipfire (`zoom == 1.0`), ADS (`<= 1.5x`), or Sniper scope (`> 1.5x`).
    #[must_use]
    pub fn effective_zoom_sens_scale(&self, zoom_factor: f64, is_sniper_scope: bool) -> f64 {
        if zoom_factor <= 1.0001 {
            return 1.0;
        }
        let user_mult = if is_sniper_scope {
            self.settings.scoped_multiplier
        } else {
            self.settings.ads_multiplier
        };
        (1.0 / zoom_factor) * user_mult
    }

    /// Converts raw mouse delta counts into `(delta_yaw_deg, delta_pitch_deg)`.
    #[must_use]
    pub fn counts_to_angle_delta(
        &self,
        raw_dx: f64,
        raw_dy: f64,
        zoom_factor: f64,
        is_sniper_scope: bool,
    ) -> (f64, f64) {
        let scale = self.effective_zoom_sens_scale(zoom_factor, is_sniper_scope);
        let dyaw = raw_dx * self.settings.in_game_sens * self.yaw_deg_per_count * scale;
        let y_sign = if self.settings.y_invert { 1.0 } else { -1.0 };
        let dpitch = raw_dy * self.settings.in_game_sens * self.pitch_deg_per_count * scale * y_sign;
        (dyaw, dpitch)
    }
}

/// Snapshot of keyboard and button state for the 128 Hz simulation tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct ActionInputState {
    pub move_forward: bool,
    pub move_backward: bool,
    pub move_left: bool,
    pub move_right: bool,
    pub walk_held: bool,
    pub crouch_held: bool,
    pub jump_pressed: bool,
    pub fire_held: bool,
    pub fire_just_pressed: bool,
    pub ads_held: bool,
    pub ads_just_pressed: bool,
    pub reload_pressed: bool,
    pub slot_request: Option<u8>,
    pub quick_switch_pressed: bool,
}

/// Captures raw `WM_INPUT` mouse motion counts and key/button edges with zero heap allocations.
#[derive(Debug, Default)]
pub struct RawInputReader {
    pending_dx: f64,
    pending_dy: f64,
    state: ActionInputState,
    latched_forward: bool,
    latched_backward: bool,
    latched_left: bool,
    latched_right: bool,
    cursor_captured: bool,
}

impl RawInputReader {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear_held_inputs(&mut self) {
        self.pending_dx = 0.0;
        self.pending_dy = 0.0;
        self.state = ActionInputState::default();
        self.latched_forward = false;
        self.latched_backward = false;
        self.latched_left = false;
        self.latched_right = false;
    }

    pub fn set_cursor_captured(&mut self, captured: bool) {
        self.cursor_captured = captured;
        self.pending_dx = 0.0;
        self.pending_dy = 0.0;
        if !captured {
            self.clear_held_inputs();
        }
    }

    #[must_use]
    pub fn is_cursor_captured(&self) -> bool {
        self.cursor_captured
    }

    /// Accumulates raw integer/sub-count mouse motion from `DeviceEvent::MouseMotion`.
    pub fn push_raw_mouse_motion(&mut self, dx: f64, dy: f64) {
        if !self.cursor_captured {
            return;
        }
        if dx.is_finite() {
            self.pending_dx += dx;
        }
        if dy.is_finite() {
            self.pending_dy += dy;
        }
    }

    #[must_use]
    pub fn pending_mouse_delta(&self) -> (f64, f64) {
        (self.pending_dx, self.pending_dy)
    }

    /// Drains accumulated raw mouse counts immediately prior to frame rendering.
    pub fn take_raw_mouse_delta(&mut self) -> (f64, f64) {
        let out = (self.pending_dx, self.pending_dy);
        self.pending_dx = 0.0;
        self.pending_dy = 0.0;
        out
    }

    pub fn handle_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        if !self.cursor_captured {
            return;
        }
        let pressed = state == ElementState::Pressed;
        match button {
            MouseButton::Left => {
                if pressed && !self.state.fire_held {
                    self.state.fire_just_pressed = true;
                }
                self.state.fire_held = pressed;
            }
            MouseButton::Right => {
                if pressed && !self.state.ads_held {
                    self.state.ads_just_pressed = true;
                }
                self.state.ads_held = pressed;
            }
            _ => {}
        }
    }

    pub fn handle_key_event(&mut self, event: &KeyEvent) {
        let pressed = event.state == ElementState::Pressed;
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        self.handle_key_code(code, pressed, event.repeat);
    }

    /// Processes a resolved physical `KeyCode` press/release (shared by live winit events and tests).
    pub fn handle_key_code(&mut self, code: KeyCode, pressed: bool, repeat: bool) {
        if pressed && repeat {
            return;
        }

        match code {
            KeyCode::KeyW => {
                self.state.move_forward = pressed;
                if pressed {
                    self.latched_forward = true;
                }
            }
            KeyCode::KeyS => {
                self.state.move_backward = pressed;
                if pressed {
                    self.latched_backward = true;
                }
            }
            KeyCode::KeyA => {
                self.state.move_left = pressed;
                if pressed {
                    self.latched_left = true;
                }
            }
            KeyCode::KeyD => {
                self.state.move_right = pressed;
                if pressed {
                    self.latched_right = true;
                }
            }
            KeyCode::ShiftLeft | KeyCode::ShiftRight => self.state.walk_held = pressed,
            KeyCode::ControlLeft | KeyCode::ControlRight => self.state.crouch_held = pressed,
            KeyCode::Space if pressed => {
                self.state.jump_pressed = true;
            }
            KeyCode::KeyR if pressed => {
                self.state.reload_pressed = true;
            }
            KeyCode::Digit1 if pressed => {
                self.state.slot_request = Some(1);
            }
            KeyCode::Digit2 if pressed => {
                // Slot 2 sidearm unused in streamlined primary + melee loadout.
            }
            KeyCode::Digit3 if pressed => {
                self.state.slot_request = Some(3);
            }
            KeyCode::KeyQ if pressed => {
                self.state.quick_switch_pressed = true;
            }
            _ => {}
        }
    }

    /// Consumes edge-triggered actions + 1-tick sub-frame tap latches cleanly.
    pub fn consume_tick_input(&mut self) -> ActionInputState {
        let mut snapshot = self.state;
        snapshot.move_forward |= self.latched_forward;
        snapshot.move_backward |= self.latched_backward;
        snapshot.move_left |= self.latched_left;
        snapshot.move_right |= self.latched_right;

        self.latched_forward = false;
        self.latched_backward = false;
        self.latched_left = false;
        self.latched_right = false;
        self.state.jump_pressed = false;
        self.state.fire_just_pressed = false;
        self.state.ads_just_pressed = false;
        self.state.reload_pressed = false;
        self.state.slot_request = None;
        self.state.quick_switch_pressed = false;
        snapshot
    }

    /// Applies an explicit physical movement key press/release (used by key state resets & tests).
    pub fn set_movement_key(&mut self, code: KeyCode, pressed: bool, repeat: bool) {
        if pressed && repeat {
            return;
        }
        match code {
            KeyCode::KeyW => {
                self.state.move_forward = pressed;
                if pressed {
                    self.latched_forward = true;
                }
            }
            KeyCode::KeyS => {
                self.state.move_backward = pressed;
                if pressed {
                    self.latched_backward = true;
                }
            }
            KeyCode::KeyA => {
                self.state.move_left = pressed;
                if pressed {
                    self.latched_left = true;
                }
            }
            KeyCode::KeyD => {
                self.state.move_right = pressed;
                if pressed {
                    self.latched_right = true;
                }
            }
            KeyCode::ShiftLeft | KeyCode::ShiftRight => self.state.walk_held = pressed,
            KeyCode::ControlLeft | KeyCode::ControlRight => self.state.crouch_held = pressed,
            _ => {}
        }
    }
}

/// First-person camera controller in right-handed Y-up metric coordinates:
/// `+Y` up, `-Z` forward at `yaw = 0, base_pitch_deg = 0`, `+X` right.
#[derive(Debug, Clone)]
pub struct CameraController {
    pub yaw_deg: f64,
    pub base_pitch_deg: f64,
    pub pitch_clamp_deg: f64,
}

impl CameraController {
    #[must_use]
    pub fn new(pitch_clamp_deg: f64) -> Self {
        Self {
            yaw_deg: 0.0,
            base_pitch_deg: 0.0,
            pitch_clamp_deg,
        }
    }

    /// Applies raw mouse count delta immediately before frame render for zero 1-tick input lag.
    /// When raw deltas are both `0.0` (or non-finite), `yaw_deg` and `base_pitch_deg` remain untouched.
    pub fn apply_raw_delta(
        &mut self,
        mapper: &SensitivityMapper,
        raw_dx: f64,
        raw_dy: f64,
        zoom_factor: f64,
        is_sniper_scope: bool,
    ) {
        let dx = if raw_dx.is_finite() { raw_dx } else { 0.0 };
        let dy = if raw_dy.is_finite() { raw_dy } else { 0.0 };
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let (dyaw, dpitch) =
            mapper.counts_to_angle_delta(dx, dy, zoom_factor, is_sniper_scope);
        self.yaw_deg = (self.yaw_deg + dyaw).rem_euclid(360.0);
        self.base_pitch_deg =
            (self.base_pitch_deg + dpitch).clamp(-self.pitch_clamp_deg, self.pitch_clamp_deg);
    }

    /// Computes effective pitch in degrees by composing `base_pitch_deg` with transient recoil and shake
    /// offsets purely at read/render time (never mutating `base_pitch_deg`).
    #[must_use]
    pub fn effective_pitch_deg(
        &self,
        recoil_pitch_offset: f64,
        shake_pitch_offset: f32,
    ) -> f64 {
        (self.base_pitch_deg + recoil_pitch_offset + f64::from(shake_pitch_offset))
            .clamp(-self.pitch_clamp_deg, self.pitch_clamp_deg)
    }

    /// Returns `(forward, right, up)` unit basis vectors including optional transient recoil pitch/yaw offset.
    #[must_use]
    pub fn basis_with_recoil(&self, recoil_yaw_deg: f64, recoil_pitch_offset: f64) -> (Vec3, Vec3, Vec3) {
        let yaw_rad = (self.yaw_deg + recoil_yaw_deg).to_radians();
        let pitch_rad = self
            .effective_pitch_deg(recoil_pitch_offset, 0.0)
            .to_radians();

        let cos_p = pitch_rad.cos();
        let sin_p = pitch_rad.sin();
        let cos_y = yaw_rad.cos();
        let sin_y = yaw_rad.sin();

        // Yaw = 0 faces -Z; increasing yaw turns clockwise (right, toward +X).
        let forward = Vec3::new(
            (sin_y * cos_p) as f32,
            sin_p as f32,
            (-cos_y * cos_p) as f32,
        )
        .normalize();
        let right = Vec3::new(cos_y as f32, 0.0, sin_y as f32).normalize();
        let up = right.cross(forward).normalize();
        (forward, right, up)
    }

    #[must_use]
    pub fn view_matrix(
        &self,
        eye_pos: Vec3,
        recoil_yaw_deg: f64,
        recoil_pitch_offset: f64,
    ) -> Mat4 {
        self.view_matrix_with_shake(eye_pos, recoil_yaw_deg, recoil_pitch_offset, 0.0, 0.0)
    }

    #[must_use]
    pub fn view_matrix_with_shake(
        &self,
        eye_pos: Vec3,
        recoil_yaw_deg: f64,
        recoil_pitch_offset: f64,
        shake_pitch_offset: f32,
        shake_roll_deg: f32,
    ) -> Mat4 {
        let (forward, _, mut up) = self.basis_with_recoil(
            recoil_yaw_deg,
            recoil_pitch_offset + f64::from(shake_pitch_offset),
        );
        if shake_roll_deg.abs() > 1e-4 {
            let roll = glam::Quat::from_axis_angle(forward, shake_roll_deg.to_radians());
            up = (roll * up).normalize();
        }
        glam::camera::rh::view::look_to_mat4(eye_pos, forward, up)
    }

    #[must_use]
    pub fn projection_matrix(
        &self,
        mapper: &SensitivityMapper,
        viewport_aspect: f32,
        zoom_factor: f64,
        near_m: f32,
        far_m: f32,
    ) -> Mat4 {
        let vfov_rad = mapper
            .zoomed_vfov_deg(zoom_factor, f64::from(viewport_aspect))
            .to_radians() as f32;
        glam::camera::rh::proj::directx::perspective(
            vfov_rad,
            viewport_aspect.max(0.1),
            near_m,
            far_m,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameConfig;

    #[test]
    fn sensitivity_cm_per_360_and_counts_match_valorant() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("test config");

        let mapper_41 = SensitivityMapper::from_config(
            &cfg.camera,
            SensitivitySettings {
                in_game_sens: 0.410,
                dpi: 800,
                ..Default::default()
            },
        );
        let cm_41 = mapper_41.cm_per_360();
        assert!(
            (cm_41 - 39.826).abs() <= 0.01,
            "expected 39.826 ± 0.01, got {cm_41}"
        );

        let (dyaw, _) = mapper_41.counts_to_angle_delta(12543.554, 0.0, 1.0, false);
        assert!(
            (dyaw - 360.0).abs() <= 0.01,
            "expected 360.00 ± 0.01, got {dyaw}"
        );

        let mapper_1 = SensitivityMapper::from_config(
            &cfg.camera,
            SensitivitySettings {
                in_game_sens: 1.000,
                dpi: 800,
                ..Default::default()
            },
        );
        let cm_1 = mapper_1.cm_per_360();
        assert!(
            (cm_1 - 16.329).abs() <= 0.01,
            "expected 16.329 ± 0.01, got {cm_1}"
        );
    }

    #[test]
    fn vfov_at_16_9_matches_valorant_70_533_deg() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("test config");
        let mapper = SensitivityMapper::from_config(&cfg.camera, SensitivitySettings::default());
        let vfov = mapper.zoomed_vfov_deg(1.0, 16.0 / 9.0);
        assert!(
            (vfov - 70.533).abs() <= 0.01,
            "expected 70.533 ± 0.01, got {vfov}"
        );
    }

    #[test]
    fn focal_length_zoom_scaling_matches_zero_percent_monitor_distance() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("test config");
        let mapper = SensitivityMapper::from_config(&cfg.camera, SensitivitySettings::default());
        let base_half_tan = (mapper.base_vfov_deg() * 0.5).to_radians().tan();
        let zoom_25 = (mapper.zoomed_vfov_deg(2.5, 16.0 / 9.0) * 0.5)
            .to_radians()
            .tan();
        assert!(((base_half_tan / zoom_25) - 2.5).abs() < 1e-6);

        let (hip_dyaw, _) = mapper.counts_to_angle_delta(1000.0, 0.0, 1.0, false);
        let (ads_dyaw, _) = mapper.counts_to_angle_delta(1000.0, 0.0, 1.25, false);
        assert!((ads_dyaw - hip_dyaw / 1.25).abs() < 1e-6);
    }

    #[test]
    fn sub_tick_tap_latch_and_focus_loss_clear_work_cleanly() {
        let mut reader = RawInputReader::new();
        reader.set_cursor_captured(true);
        // Tap & release A completely before the next 128 Hz tick consumes input
        reader.set_movement_key(KeyCode::KeyA, true, false);
        reader.set_movement_key(KeyCode::KeyA, false, false);

        let tick1 = reader.consume_tick_input();
        assert!(tick1.move_left, "1-tick tap latch must preserve fast counter-strafe tap");

        let tick2 = reader.consume_tick_input();
        assert!(!tick2.move_left, "tap latch must expire after 1 tick");

        reader.set_movement_key(KeyCode::KeyD, true, false);
        reader.clear_held_inputs();
        assert!(!reader.consume_tick_input().move_right);
    }

    #[test]
    fn cross_device_dpi_converter_preserves_exact_edpi_and_cm_per_360() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("test config");
        let conv = CrossDeviceDpiConfig {
            val_sens: 0.410,
            main_mouse_dpi: 800,
            use_different_mouse: true,
            current_mouse_dpi: 1600,
        };
        assert!((conv.effective_sens() - 0.205).abs() <= 0.0001);

        let mut base_settings = SensitivitySettings::default();
        CrossDeviceDpiConfig {
            use_different_mouse: false,
            ..conv
        }
        .sync_to_settings(&mut base_settings);
        let base_cm = SensitivityMapper::from_config(&cfg.camera, base_settings).cm_per_360();

        let mut alt_settings = SensitivitySettings::default();
        conv.sync_to_settings(&mut alt_settings);
        let alt_cm = SensitivityMapper::from_config(&cfg.camera, alt_settings).cm_per_360();

        assert!(
            (base_cm - alt_cm).abs() <= 0.001,
            "expected identical cm/360, got base={base_cm:.4} alt={alt_cm:.4}"
        );
    }

    #[test]
    fn stationary_operator_scope_has_zero_pitch_and_yaw_drift() {
        use crate::sim::tick::TICK_DT_F32;
        use crate::sim::weapons::{CameraShake, WeaponController, WeaponId};

        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let mapper = SensitivityMapper::from_config(&cfg.camera, SensitivitySettings::default());
        let mut reader = RawInputReader::new();
        reader.set_cursor_captured(true);
        let mut camera = CameraController::new(cfg.camera.pitch_clamp_deg.value);
        camera.yaw_deg = 37.25;
        camera.base_pitch_deg = -2.125;

        let mut wpn = WeaponController::new(WeaponId::Awp, &cfg.weapons);
        let mut shake = CameraShake::default();

        for expected_tier in [1_u8, 2_u8] {
            wpn.cycle_zoom(&cfg.weapons);
            assert_eq!(wpn.zoom_tier, expected_tier);
            assert!(wpn.is_sniper_scoped());
            let pitch_start = camera.base_pitch_deg;
            let yaw_start = camera.yaw_deg;

            for _ in 0..640 {
                let (raw_dx, raw_dy) = reader.take_raw_mouse_delta();
                assert_eq!(raw_dx, 0.0);
                assert_eq!(raw_dy, 0.0);
                assert_eq!(reader.pending_mouse_delta(), (0.0, 0.0));

                camera.apply_raw_delta(
                    &mapper,
                    raw_dx,
                    raw_dy,
                    wpn.zoom_factor(&cfg.weapons),
                    wpn.is_sniper_scoped(),
                );
                wpn.step_tick(TICK_DT_F32, &cfg.weapons);
                let (shake_pitch, shake_roll) =
                    shake.step(TICK_DT_F32, wpn.reload_progress(&cfg.weapons), true);

                let render_pitch =
                    camera.effective_pitch_deg(wpn.recoil_pitch_offset(), shake_pitch);
                let _view = camera.view_matrix_with_shake(
                    Vec3::new(0.0, 1.64, 0.0),
                    wpn.recoil_yaw_deg,
                    wpn.recoil_pitch_offset(),
                    shake_pitch,
                    shake_roll,
                );
                assert!((render_pitch - pitch_start).abs() < 1e-6);
            }

            assert!(
                (camera.base_pitch_deg - pitch_start).abs() < 1e-6,
                "tier {expected_tier} stationary base pitch drifted"
            );
            assert!(
                (camera.yaw_deg - yaw_start).abs() < 1e-6,
                "tier {expected_tier} stationary yaw drifted"
            );
        }
    }

    #[test]
    fn scoped_operator_post_shot_settles_with_zero_residual_drift() {
        use crate::sim::movement::PlayerMovementState;
        use crate::sim::tick::TICK_DT_F32;
        use crate::sim::weapons::{CameraShake, WeaponController, WeaponId};

        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let mapper = SensitivityMapper::from_config(&cfg.camera, SensitivitySettings::default());
        let player = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let mut reader = RawInputReader::new();
        reader.set_cursor_captured(true);

        for target_tier in [1_u8, 2_u8] {
            let mut camera = CameraController::new(cfg.camera.pitch_clamp_deg.value);
            camera.yaw_deg = 12.5;
            camera.base_pitch_deg = 3.5;
            let pre_shot_pitch = camera.base_pitch_deg;

            let mut wpn = WeaponController::new(WeaponId::Awp, &cfg.weapons);
            wpn.auto_rescope = true;
            for _ in 0..target_tier {
                wpn.cycle_zoom(&cfg.weapons);
            }
            assert_eq!(wpn.zoom_tier, target_tier);
            assert_eq!(camera.base_pitch_deg, pre_shot_pitch);

            // Push & consume a real delta first, then verify accumulator zeroes cleanly before shot settle.
            reader.push_raw_mouse_motion(10.0, -5.0);
            let (init_dx, init_dy) = reader.take_raw_mouse_delta();
            assert_eq!(reader.pending_mouse_delta(), (0.0, 0.0));
            camera.apply_raw_delta(
                &mapper,
                init_dx,
                init_dy,
                wpn.zoom_factor(&cfg.weapons),
                wpn.is_sniper_scoped(),
            );
            let settled_target_pitch = camera.base_pitch_deg;

            let basis =
                camera.basis_with_recoil(wpn.recoil_yaw_deg, wpn.recoil_pitch_offset());
            assert!(
                wpn.try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                    .is_some()
            );
            assert_eq!(wpn.zoom_tier, target_tier);
            assert!(wpn.recoil_pitch_offset() > 0.0);
            assert_eq!(camera.base_pitch_deg, settled_target_pitch);

            let mut shake = CameraShake::default();
            for tick in 0..256 {
                let (raw_dx, raw_dy) = reader.take_raw_mouse_delta();
                assert_eq!((raw_dx, raw_dy), (0.0, 0.0));
                camera.apply_raw_delta(
                    &mapper,
                    raw_dx,
                    raw_dy,
                    wpn.zoom_factor(&cfg.weapons),
                    wpn.is_sniper_scoped(),
                );
                wpn.step_tick(TICK_DT_F32, &cfg.weapons);
                assert!(
                    wpn.recoil_pitch_offset() >= 0.0,
                    "recoil recovery must never overshoot negative"
                );
                if tick == 45 {
                    assert_eq!(wpn.zoom_tier, 0, "bolt rack unscopes mid-cycle");
                }
                let _ = shake.step(TICK_DT_F32, wpn.reload_progress(&cfg.weapons), true);
            }

            assert_eq!(wpn.zoom_tier, target_tier);
            assert_eq!(wpn.recoil_pitch_offset(), 0.0);
            assert_eq!(shake.shake_pitch_offset(), 0.0);
            assert_eq!(shake.pitch_velocity_deg, 0.0);
            let final_render_pitch = camera
                .effective_pitch_deg(wpn.recoil_pitch_offset(), shake.shake_pitch_offset());
            assert!(
                (final_render_pitch - settled_target_pitch).abs() < 1e-5,
                "expected final render pitch == pre-shot pitch, diff = {}",
                (final_render_pitch - settled_target_pitch).abs()
            );
            assert_eq!(camera.base_pitch_deg, settled_target_pitch);
        }

        // Also ensure CameraShake springs snap offset and velocity cleanly to 0.0 after reload impulses.
        let mut shake = CameraShake::default();
        let _ = shake.step(TICK_DT_F32, Some(0.10), true);
        let _ = shake.step(TICK_DT_F32, Some(0.20), true);
        let _ = shake.step(TICK_DT_F32, Some(0.60), true);
        assert!(shake.shake_pitch_offset().abs() > 0.1);
        for _ in 0..128 {
            let _ = shake.step(TICK_DT_F32, None, true);
        }
        assert_eq!(shake.shake_pitch_offset(), 0.0);
        assert_eq!(shake.pitch_velocity_deg, 0.0);
    }

    #[test]
    fn tactical_slot_keybinds_support_1_3_q_and_ignore_2() {
        let mut reader = RawInputReader::new();
        reader.handle_key_code(KeyCode::Digit1, true, false);
        assert_eq!(reader.consume_tick_input().slot_request, Some(1));

        reader.handle_key_code(KeyCode::Digit2, true, false);
        let s2 = reader.consume_tick_input();
        assert_eq!(s2.slot_request, None);
        assert!(!s2.quick_switch_pressed);

        reader.handle_key_code(KeyCode::Digit3, true, false);
        assert_eq!(reader.consume_tick_input().slot_request, Some(3));

        reader.handle_key_code(KeyCode::KeyQ, true, false);
        let sq = reader.consume_tick_input();
        assert!(sq.quick_switch_pressed);
        assert!(!reader.consume_tick_input().quick_switch_pressed);
    }
}
