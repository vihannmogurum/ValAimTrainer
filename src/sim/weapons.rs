use glam::Vec3;

use crate::config::{MovementConfig, WeaponConfig, WeaponsConfig};
use crate::sim::hitbox::HitZone;
use crate::sim::movement::PlayerMovementState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WeaponId {
    Vandal,
    Phantom,
    Sheriff,
    Operator,
}

impl WeaponId {
    pub const ALL: [Self; 4] = [Self::Vandal, Self::Phantom, Self::Sheriff, Self::Operator];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Vandal => "Vandal",
            Self::Phantom => "Phantom",
            Self::Sheriff => "Sheriff",
            Self::Operator => "Operator",
        }
    }

    #[must_use]
    pub const fn is_automatic(self) -> bool {
        matches!(self, Self::Vandal | Self::Phantom)
    }

    #[must_use]
    pub const fn is_sniper(self) -> bool {
        matches!(self, Self::Operator)
    }

    #[must_use]
    pub const fn from_slot(slot: u8) -> Option<Self> {
        match slot {
            1 => Some(Self::Vandal),
            2 => Some(Self::Phantom),
            3 => Some(Self::Sheriff),
            4 => Some(Self::Operator),
            _ => None,
        }
    }

    #[must_use]
    pub fn config(self, weapons: &WeaponsConfig) -> &WeaponConfig {
        match self {
            Self::Vandal => &weapons.vandal,
            Self::Phantom => &weapons.phantom,
            Self::Sheriff => &weapons.sheriff,
            Self::Operator => &weapons.operator,
        }
    }
}

/// Target bot armor preset rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmorRule {
    Standard150,
    Light100,
    OneTapHsOnly,
}

impl ArmorRule {
    #[must_use]
    pub const fn max_hp(self) -> f32 {
        match self {
            Self::Standard150 => 150.0,
            Self::Light100 => 100.0,
            Self::OneTapHsOnly => 150.0,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Standard150 => "150 HP Standard",
            Self::Light100 => "100 HP Light",
            Self::OneTapHsOnly => "One-Tap HS Only",
        }
    }
}

/// Deterministic zero-allocation Xorshift64 PRNG for spread sampling & bot timing.
#[derive(Debug, Clone)]
pub struct FastRng {
    state: u64,
}

impl FastRng {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// Uniform float in `[0.0, 1.0)`.
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }
}

/// Single bullet sample stored in the pre-allocated live Shooting Error ring buffer.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShootingErrorSample {
    pub movement_error_deg: f32,
    pub firing_error_deg: f32,
    pub in_deadzone: bool,
    pub hit: bool,
    pub headshot: bool,
}

/// Fixed-capacity ring buffer (`32` samples) for zero-allocation Shooting Error HUD telemetry.
#[derive(Debug, Clone)]
pub struct ShootingErrorRing {
    samples: [ShootingErrorSample; 32],
    head: usize,
    len: usize,
}

impl Default for ShootingErrorRing {
    fn default() -> Self {
        Self::new()
    }
}

impl ShootingErrorRing {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            samples: [ShootingErrorSample {
                movement_error_deg: 0.0,
                firing_error_deg: 0.0,
                in_deadzone: true,
                hit: false,
                headshot: false,
            }; 32],
            head: 0,
            len: 0,
        }
    }

    pub fn push(&mut self, sample: ShootingErrorSample) {
        self.samples[self.head] = sample;
        self.head = (self.head + 1) % self.samples.len();
        if self.len < self.samples.len() {
            self.len += 1;
        }
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// Returns ordered samples from oldest (`0`) to newest (`len - 1`) without heap allocation.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[must_use]
    pub fn get_chronological(&self, index: usize) -> Option<ShootingErrorSample> {
        if index >= self.len {
            return None;
        }
        let cap = self.samples.len();
        let start = (self.head + cap - self.len) % cap;
        Some(self.samples[(start + index) % cap])
    }
}

/// Fired shot telemetry returned synchronously by [`WeaponController::try_fire`].
#[derive(Debug, Clone, Copy)]
pub struct FiredShot {
    pub weapon: WeaponId,
    pub ray_dir: Vec3,
    pub movement_error_deg: f32,
    pub firing_error_deg: f32,
    pub base_spread_deg: f32,
    pub total_spread_deg: f32,
    pub in_deadzone: bool,
}

/// Complete weapon recoil, spread, zoom, magazine, and damage controller.
#[derive(Debug, Clone)]
pub struct WeaponController {
    pub active: WeaponId,
    pub ammo: u32,
    pub fire_cooldown_sec: f32,
    pub reload_timer_sec: f32,
    pub equip_timer_sec: f32,
    pub bolt_cycle_sec: f32,
    pub unscope_timer_sec: f32,
    pub pending_rescope_tier: Option<u8>,
    pub auto_rescope: bool,
    pub infinite_ammo: bool,
    pub hold_to_scope: bool,
    pub firing_error_deg: f32,
    pub recoil_pitch_deg: f64,
    pub recoil_yaw_deg: f64,
    pub zoom_tier: u8,
    pub burst_count: u32,
    pub rng: FastRng,
    pub error_ring: ShootingErrorRing,
}

impl WeaponController {
    #[must_use]
    pub fn new(initial: WeaponId, weapons: &WeaponsConfig) -> Self {
        let mag = initial.config(weapons).magazine_size.as_f32() as u32;
        Self {
            active: initial,
            ammo: mag,
            fire_cooldown_sec: 0.0,
            reload_timer_sec: 0.0,
            equip_timer_sec: 0.0,
            bolt_cycle_sec: 0.0,
            unscope_timer_sec: 0.0,
            pending_rescope_tier: None,
            auto_rescope: true,
            infinite_ammo: true,
            hold_to_scope: false,
            firing_error_deg: 0.0,
            recoil_pitch_deg: 0.0,
            recoil_yaw_deg: 0.0,
            zoom_tier: 0,
            burst_count: 0,
            rng: FastRng::new(0x5641_4C5F_4149_4D31),
            error_ring: ShootingErrorRing::new(),
        }
    }

    pub fn switch_weapon(&mut self, next: WeaponId, weapons: &WeaponsConfig, instant: bool) {
        if self.active == next && !instant {
            return;
        }
        self.active = next;
        let cfg = next.config(weapons);
        self.ammo = cfg.magazine_size.as_f32() as u32;
        self.fire_cooldown_sec = 0.0;
        self.reload_timer_sec = 0.0;
        self.equip_timer_sec = if instant { 0.0 } else { cfg.equip_time_sec.as_f32() * 0.35 };
        self.bolt_cycle_sec = 0.0;
        self.unscope_timer_sec = 0.0;
        self.pending_rescope_tier = None;
        self.firing_error_deg = 0.0;
        self.recoil_pitch_deg = 0.0;
        self.recoil_yaw_deg = 0.0;
        self.zoom_tier = 0;
        self.burst_count = 0;
    }

    pub fn cycle_zoom(&mut self, weapons: &WeaponsConfig) {
        self.unscope_timer_sec = 0.0;
        self.pending_rescope_tier = None;
        if self.reload_timer_sec > 0.0 {
            self.zoom_tier = 0;
            return;
        }
        let cfg = self.active.config(weapons);
        if cfg.zoom_factor.value <= 1.0001 {
            self.zoom_tier = 0;
            return;
        }
        self.zoom_tier = if self.active == WeaponId::Operator {
            (self.zoom_tier + 1) % 3
        } else {
            (self.zoom_tier + 1) % 2
        };
    }

    /// Applies optional Hold-to-Scope behavior (respecting Operator post-shot unscope rack).
    pub fn apply_hold_zoom(&mut self, ads_held: bool, weapons: &WeaponsConfig) {
        if !self.hold_to_scope {
            return;
        }
        let cfg = self.active.config(weapons);
        if cfg.zoom_factor.value <= 1.0001 || self.reload_timer_sec > 0.0 {
            self.zoom_tier = 0;
            return;
        }
        if !ads_held {
            self.zoom_tier = 0;
            self.pending_rescope_tier = None;
            return;
        }
        if self.unscope_timer_sec <= 0.0 && self.zoom_tier == 0 {
            self.zoom_tier = 1;
        }
    }

    /// Operator bolt-cycle normalized readiness (`None` for non-snipers, `0.0..=1.0` for Operator).
    #[must_use]
    pub fn bolt_ready_fraction(&self, weapons: &WeaponsConfig) -> Option<f32> {
        if self.active != WeaponId::Operator {
            return None;
        }
        if self.fire_cooldown_sec <= 0.0 {
            return Some(1.0);
        }
        let cycle = 1.0 / weapons.operator.fire_rate_rps.as_f32().max(0.1);
        Some((1.0 - self.fire_cooldown_sec / cycle).clamp(0.0, 1.0))
    }

    /// Transient upward recoil pitch offset in degrees (`>= 0.0`), applied strictly at fire/render time.
    #[must_use]
    pub fn recoil_pitch_offset(&self) -> f64 {
        self.recoil_pitch_deg
    }

    #[must_use]
    pub fn deadzone_ratio(&self, weapons: &WeaponsConfig) -> f32 {
        self.active.config(weapons).deadzone_speed_ratio.as_f32()
    }

    #[must_use]
    pub fn hipfire_run_speed_multiplier(&self, weapons: &WeaponsConfig) -> f32 {
        self.active.config(weapons).run_speed_multiplier.as_f32()
    }

    #[must_use]
    pub fn is_player_in_deadzone(
        &self,
        player: &PlayerMovementState,
        move_cfg: &MovementConfig,
        weapons: &WeaponsConfig,
    ) -> bool {
        player.is_in_deadzone_ratio(
            move_cfg,
            self.hipfire_run_speed_multiplier(weapons),
            self.deadzone_ratio(weapons),
        )
    }

    #[must_use]
    pub fn is_ads(&self) -> bool {
        self.zoom_tier > 0 && !self.active.is_sniper()
    }

    #[must_use]
    pub fn is_sniper_scoped(&self) -> bool {
        self.zoom_tier > 0 && self.active.is_sniper()
    }

    #[must_use]
    pub fn zoom_factor(&self, weapons: &WeaponsConfig) -> f64 {
        let cfg = self.active.config(weapons);
        match self.zoom_tier {
            0 => 1.0,
            1 => cfg.zoom_factor.value,
            _ => cfg.secondary_zoom_factor.value,
        }
    }

    #[must_use]
    pub fn run_speed_multiplier(&self, weapons: &WeaponsConfig) -> f32 {
        let cfg = self.active.config(weapons);
        if self.zoom_tier > 0 {
            cfg.ads_run_speed_multiplier.as_f32()
        } else {
            cfg.run_speed_multiplier.as_f32()
        }
    }

    pub fn start_reload(&mut self, weapons: &WeaponsConfig) {
        let max_ammo = self.active.config(weapons).magazine_size.as_f32() as u32;
        let allow_manual_infinite = self.infinite_ammo && self.reload_timer_sec <= 0.0;
        if (self.ammo < max_ammo && self.reload_timer_sec <= 0.0) || allow_manual_infinite {
            self.reload_timer_sec = self.active.config(weapons).reload_time_sec.as_f32();
            self.zoom_tier = 0;
            self.unscope_timer_sec = 0.0;
            self.pending_rescope_tier = None;
        }
    }

    #[must_use]
    pub fn reload_progress(&self, weapons: &WeaponsConfig) -> Option<f32> {
        if self.reload_timer_sec <= 0.0 {
            return None;
        }
        let dur = self.active.config(weapons).reload_time_sec.as_f32().max(0.1);
        Some((1.0 - self.reload_timer_sec / dur).clamp(0.0, 1.0))
    }

    pub fn instant_refill(&mut self, weapons: &WeaponsConfig) {
        self.ammo = self.active.config(weapons).magazine_size.as_f32() as u32;
        self.reload_timer_sec = 0.0;
    }

    /// Steps weapon cooldowns, reload timers, Operator auto-rescope, and recoil recovery at 128 Hz.
    pub fn step_tick(&mut self, dt: f32, weapons: &WeaponsConfig) {
        self.fire_cooldown_sec = (self.fire_cooldown_sec - dt).max(0.0);
        self.equip_timer_sec = (self.equip_timer_sec - dt).max(0.0);
        self.bolt_cycle_sec = (self.bolt_cycle_sec - dt).max(0.0);

        if self.reload_timer_sec > 0.0 {
            self.reload_timer_sec = (self.reload_timer_sec - dt).max(0.0);
            if self.reload_timer_sec <= 0.0 {
                self.ammo = self.active.config(weapons).magazine_size.as_f32() as u32;
            }
        }

        if self.unscope_timer_sec > 0.0 {
            self.unscope_timer_sec = (self.unscope_timer_sec - dt).max(0.0);
            if self.unscope_timer_sec <= 0.0 && self.reload_timer_sec <= 0.0
                && let Some(tier) = self.pending_rescope_tier.take()
                && self.active == WeaponId::Operator
                && self.auto_rescope
            {
                self.zoom_tier = tier;
            }
        }

        let cfg = self.active.config(weapons);
        let rec_time = cfg.recoil_recovery_sec.as_f32().max(0.05);
        if self.fire_cooldown_sec <= 0.01 {
            let err_decay = (-dt * (4.2 / rec_time)).exp();
            self.firing_error_deg *= err_decay;
            if self.firing_error_deg < 0.005 {
                self.firing_error_deg = 0.0;
                self.burst_count = 0;
            }
        }
        // Bolt-action recoil settles immediately during chambering so scoped aim is dead-still.
        let recoil_rate = if self.active == WeaponId::Operator {
            Some(42.0_f32)
        } else if self.fire_cooldown_sec <= 0.01 {
            Some(4.2 / rec_time)
        } else {
            None
        };
        if let Some(rate) = recoil_rate {
            let r_decay = f64::from((-dt * rate).exp()).clamp(0.0, 1.0);
            self.recoil_pitch_deg = (self.recoil_pitch_deg * r_decay).max(0.0);
            self.recoil_yaw_deg *= r_decay;
            if !self.recoil_pitch_deg.is_finite()
                || (self.recoil_pitch_deg <= 1e-5 && self.recoil_yaw_deg.abs() <= 1e-5)
            {
                self.recoil_pitch_deg = 0.0;
                self.recoil_yaw_deg = 0.0;
            }
        }
    }

    /// Computes live movement error in degrees: strictly `0.0` inside weapon deadzone (`27.5%`, or `15.0%` Operator).
    #[must_use]
    pub fn current_movement_error_deg(
        &self,
        player: &PlayerMovementState,
        move_cfg: &MovementConfig,
        weapons: &WeaponsConfig,
    ) -> f32 {
        let hipfire_mult = self.hipfire_run_speed_multiplier(weapons);
        let w_cfg = self.active.config(weapons);
        if !player.grounded {
            return w_cfg.air_error_deg.as_f32();
        }
        let max_run = player.max_run_speed(move_cfg, hipfire_mult);
        let speed_ratio = player.horizontal_speed() / max_run.max(0.01);
        let deadzone_ratio = w_cfg.deadzone_speed_ratio.as_f32();
        if speed_ratio <= deadzone_ratio {
            return 0.0;
        }
        if player.crouched {
            return w_cfg.crouch_move_error_deg.as_f32();
        }
        let walk_thresh = move_cfg.walk_speed_ratio_of_run.as_f32() + 0.02;
        let walk_err = w_cfg.walk_error_deg.as_f32();
        let run_err = w_cfg.run_error_deg.as_f32();
        if speed_ratio <= walk_thresh {
            return walk_err;
        }
        let t = ((speed_ratio - walk_thresh) / (0.88 - walk_thresh).max(0.05)).clamp(0.0, 1.0);
        walk_err + (run_err - walk_err) * t
    }

    /// Attempts to fire a bullet given camera basis `(forward, right, up)` and player state.
    pub fn try_fire(
        &mut self,
        wants_fire: bool,
        just_pressed: bool,
        player: &PlayerMovementState,
        basis: (Vec3, Vec3, Vec3),
        move_cfg: &MovementConfig,
        weapons: &WeaponsConfig,
    ) -> Option<FiredShot> {
        let trigger = if self.active.is_automatic() {
            wants_fire
        } else {
            just_pressed
        };
        let cfg = self.active.config(weapons);
        let max_mag = cfg.magazine_size.as_f32() as u32;
        // Allow instant cancel-to-shoot on tactile reloads when Infinite Ammo is enabled
        if self.infinite_ammo && self.reload_timer_sec > 0.0 && trigger {
            self.reload_timer_sec = 0.0;
            self.ammo = max_mag;
        }
        if !trigger
            || self.fire_cooldown_sec > 0.0
            || self.reload_timer_sec > 0.0
            || self.equip_timer_sec > 0.0
        {
            return None;
        }
        if self.infinite_ammo {
            self.ammo = max_mag;
        } else if self.ammo == 0 {
            self.start_reload(weapons);
            return None;
        }

        let rps = if self.zoom_tier > 0 {
            cfg.ads_fire_rate_rps.as_f32()
        } else {
            cfg.fire_rate_rps.as_f32()
        };
        self.fire_cooldown_sec = 1.0 / rps.max(0.1);
        if !self.infinite_ammo {
            self.ammo -= 1;
        }

        let in_deadzone = self.is_player_in_deadzone(player, move_cfg, weapons);
        let movement_error_deg = self.current_movement_error_deg(player, move_cfg, weapons);
        let crouch_mult = if player.crouched {
            cfg.crouch_spread_multiplier.as_f32()
        } else {
            1.0
        };
        let base_spread_deg = if self.zoom_tier > 0 {
            cfg.ads_first_shot_inaccuracy_deg.as_f32() * crouch_mult
        } else {
            cfg.first_shot_inaccuracy_deg.as_f32() * crouch_mult
        };
        let pre_shot_firing_err = self.firing_error_deg * crouch_mult;
        let total_spread_deg = base_spread_deg + movement_error_deg + pre_shot_firing_err;

        // Sample uniform angular perturbation inside spread cone
        let angle_rad = total_spread_deg.to_radians() * self.rng.next_f32().sqrt();
        let theta = self.rng.next_f32() * std::f32::consts::TAU;
        let (forward, right, up) = basis;
        let ray_dir = (forward
            + right * (angle_rad.sin() * theta.cos())
            + up * (angle_rad.sin() * theta.sin()))
        .normalize();

        // Update recoil & firing error for subsequent shots
        self.burst_count = self.burst_count.saturating_add(1);
        let err_step = cfg.firing_error_per_shot_deg.as_f32();
        let err_max = cfg.max_firing_error_deg.as_f32();
        self.firing_error_deg = (self.firing_error_deg + err_step).min(err_max);

        let kick = f64::from(cfg.recoil_pitch_kick_deg.as_f32() * crouch_mult).max(0.0);
        self.recoil_pitch_deg = (self.recoil_pitch_deg + kick).clamp(0.0, 9.0);
        if self.burst_count >= 4 {
            let sway = f64::from(self.rng.range_f32(-0.28, 0.28));
            self.recoil_yaw_deg = (self.recoil_yaw_deg + sway).clamp(-2.8, 2.8);
        }

        if self.active == WeaponId::Operator {
            self.bolt_cycle_sec = self.fire_cooldown_sec;
            if self.zoom_tier > 0 {
                let prev_tier = self.zoom_tier;
                self.zoom_tier = 0; // Momentary unscope during chambering kick
                self.unscope_timer_sec = 0.30;
                self.pending_rescope_tier = if self.auto_rescope {
                    Some(prev_tier)
                } else {
                    None
                };
            }
        }
        if !self.infinite_ammo && self.ammo == 0 {
            self.start_reload(weapons);
        }

        Some(FiredShot {
            weapon: self.active,
            ray_dir,
            movement_error_deg,
            firing_error_deg: pre_shot_firing_err,
            base_spread_deg,
            total_spread_deg,
            in_deadzone,
        })
    }

    /// Computes exact VALORANT damage for weapon, hitbox zone, range (m), and armor rule.
    #[must_use]
    pub fn damage_for_hit(
        weapon: WeaponId,
        zone: HitZone,
        distance_m: f32,
        armor_rule: ArmorRule,
        weapons: &WeaponsConfig,
    ) -> f32 {
        if armor_rule == ArmorRule::OneTapHsOnly {
            return match zone {
                HitZone::Head => 1000.0,
                HitZone::Neck | HitZone::Torso | HitZone::Limb => 0.0,
            };
        }

        let cfg = weapon.config(weapons);
        let band = cfg
            .damage_ranges
            .iter()
            .find(|r| distance_m >= r.range_start_m.as_f32() && distance_m < r.range_end_m.as_f32())
            .or_else(|| cfg.damage_ranges.last());

        let Some(range) = band else {
            return 0.0;
        };

        match zone {
            HitZone::Head => range.head_damage.as_f32(),
            HitZone::Neck | HitZone::Torso => range.body_damage.as_f32(),
            HitZone::Limb => range.leg_damage.as_f32(),
        }
    }
}

/// Immutable frame snapshot consumed by `SceneBatch::populate_viewmodel`.
#[derive(Debug, Clone, Copy)]
pub struct ViewmodelPose {
    pub weapon: WeaponId,
    pub hidden: bool,
    pub show_muzzle_flash: bool,
    pub recoil_kick_z: f32,
    pub recoil_pitch_rad: f32,
    pub sway_x: f32,
    pub sway_y: f32,
    pub strafe_roll_rad: f32,
    pub ads_blend: f32,
    pub reload_t: f32,
    pub reload_tilt_roll_rad: f32,
    pub reload_tilt_pitch_rad: f32,
    pub reload_drop_y: f32,
    pub mag_offset: Vec3,
    pub bolt_offset_z: f32,
    pub cyl_swing_x: f32,
}

/// Damped-spring tactical camera shake applied visually only (never affects aim ray or true yaw/pitch).
#[derive(Debug, Clone, Copy, Default)]
pub struct CameraShake {
    pub pitch_offset_deg: f32,
    pub roll_offset_deg: f32,
    pub pitch_velocity_deg: f32,
    pub roll_velocity_deg: f32,
    last_reload_t: Option<f32>,
}

impl CameraShake {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Transient reload camera-shake pitch offset in degrees (`0.0` when settled).
    #[must_use]
    pub fn shake_pitch_offset(&self) -> f32 {
        self.pitch_offset_deg
    }

    /// Advances damped camera shake (`~110 ms` decay, strictly `<= 0.70 deg`) from reload beat crossings.
    pub fn step(&mut self, dt_sec: f32, reload_progress: Option<f32>, enabled: bool) -> (f32, f32) {
        if !enabled {
            self.reset();
            return (0.0, 0.0);
        }
        let dt = dt_sec.clamp(0.0, 0.1);
        let prev_pitch = self.pitch_offset_deg;
        let prev_roll = self.roll_offset_deg;
        let decay = (-dt * 21.0).exp();
        self.pitch_offset_deg *= decay;
        self.roll_offset_deg *= decay;

        if let Some(t) = reload_progress {
            let prev = self.last_reload_t.unwrap_or(0.0);
            if prev < 0.18 && t >= 0.18 {
                self.pitch_offset_deg -= 0.18;
                self.roll_offset_deg += 0.25;
            }
            if prev < 0.55 && t >= 0.55 {
                self.pitch_offset_deg += 0.45;
                self.roll_offset_deg -= 0.40;
            }
            if prev < 0.72 && t >= 0.72 {
                self.roll_offset_deg += 0.30;
            }
            self.last_reload_t = Some(t);
        } else {
            self.last_reload_t = None;
        }

        self.pitch_offset_deg = self.pitch_offset_deg.clamp(-0.70, 0.70);
        self.roll_offset_deg = self.roll_offset_deg.clamp(-0.70, 0.70);
        if dt > 1e-6 {
            self.pitch_velocity_deg = (self.pitch_offset_deg - prev_pitch) / dt;
            self.roll_velocity_deg = (self.roll_offset_deg - prev_roll) / dt;
        } else {
            self.pitch_velocity_deg = 0.0;
            self.roll_velocity_deg = 0.0;
        }

        if self.pitch_offset_deg.abs() < 1e-4 {
            self.pitch_offset_deg = 0.0;
            self.pitch_velocity_deg = 0.0;
        }
        if self.roll_offset_deg.abs() < 1e-4 {
            self.roll_offset_deg = 0.0;
            self.roll_velocity_deg = 0.0;
        }
        (self.pitch_offset_deg, self.roll_offset_deg)
    }
}

/// Zero-allocation first-person viewmodel animation state (kickback, flash, sway, ADS, 4-stage reload).
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewmodelAnimState {
    pub recoil_kick_z: f32,
    pub recoil_pitch_rad: f32,
    pub muzzle_flash_frames: u8,
    pub sway_phase_rad: f32,
    pub sway_x: f32,
    pub sway_y: f32,
    pub strafe_roll_rad: f32,
    pub ads_blend: f32,
}

fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl ViewmodelAnimState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn on_shot_fired(&mut self, weapon: WeaponId) {
        let (kick_z, kick_pitch) = match weapon {
            WeaponId::Vandal => (0.055, 0.068),
            WeaponId::Phantom => (0.042, 0.048),
            WeaponId::Sheriff => (0.088, 0.140),
            WeaponId::Operator => (0.115, 0.165),
        };
        self.recoil_kick_z = (self.recoil_kick_z + kick_z).min(0.14);
        self.recoil_pitch_rad = (self.recoil_pitch_rad + kick_pitch).min(0.24);
        self.muzzle_flash_frames = 2;
    }

    pub fn consume_flash_frame(&mut self) {
        self.muzzle_flash_frames = self.muzzle_flash_frames.saturating_sub(1);
    }

    /// Advances smooth viewmodel spring/sway/reload state and outputs a frame pose snapshot.
    pub fn step_frame(
        &mut self,
        dt_sec: f32,
        weapon: &WeaponController,
        horizontal_speed: f32,
        strafe_right_speed: f32,
        movement_locked: bool,
        reload_progress: Option<f32>,
    ) -> ViewmodelPose {
        let dt = dt_sec.clamp(0.0, 0.1);
        self.recoil_kick_z *= (-dt * 18.0).exp();
        self.recoil_pitch_rad *= (-dt * 15.0).exp();
        if self.recoil_kick_z < 0.0002 {
            self.recoil_kick_z = 0.0;
        }
        if self.recoil_pitch_rad < 0.0002 {
            self.recoil_pitch_rad = 0.0;
        }

        let target_ads = if weapon.is_ads() { 1.0 } else { 0.0 };
        self.ads_blend += (target_ads - self.ads_blend) * (dt * 18.0).min(1.0);

        if (movement_locked && horizontal_speed <= 0.01) || weapon.is_sniper_scoped() {
            self.sway_x = 0.0;
            self.sway_y = 0.0;
            self.strafe_roll_rad = 0.0;
        } else if horizontal_speed > 0.05 && !movement_locked {
            let speed_norm = (horizontal_speed / 5.4).clamp(0.0, 1.0);
            let ads_damp = 1.0 - 0.65 * self.ads_blend;
            self.sway_phase_rad =
                (self.sway_phase_rad + dt * (7.0 + speed_norm * 5.0)).rem_euclid(std::f32::consts::TAU);
            let target_x = self.sway_phase_rad.sin() * 0.009 * speed_norm * ads_damp;
            let target_y = (self.sway_phase_rad * 2.0).cos() * 0.005 * speed_norm * ads_damp;
            let target_roll = -(strafe_right_speed / 5.4).clamp(-1.0, 1.0) * 0.040 * ads_damp;
            let lerp_k = (dt * 14.0).min(1.0);
            self.sway_x += (target_x - self.sway_x) * lerp_k;
            self.sway_y += (target_y - self.sway_y) * lerp_k;
            self.strafe_roll_rad += (target_roll - self.strafe_roll_rad) * lerp_k;
        } else {
            let decay = (-dt * 14.0).exp();
            self.sway_x *= decay;
            self.sway_y *= decay;
            self.strafe_roll_rad *= decay;
            if self.sway_x.abs() < 1e-4 {
                self.sway_x = 0.0;
            }
            if self.sway_y.abs() < 1e-4 {
                self.sway_y = 0.0;
            }
            if self.strafe_roll_rad.abs() < 1e-4 {
                self.strafe_roll_rad = 0.0;
            }
        }

        let (
            reload_t,
            reload_tilt_roll_rad,
            reload_tilt_pitch_rad,
            reload_drop_y,
            mag_offset,
            bolt_offset_z,
            cyl_swing_x,
        ) = if let Some(t) = reload_progress {
            let t = t.clamp(0.0, 1.0);
            let (roll_deg, pitch_deg, drop_y) = if t < 0.22 {
                // Stage 1: Tilt & Mag Release (+22 deg roll, +14 deg pitch)
                let k = smoothstep(t / 0.22);
                (22.0 * k, 14.0 * k, -0.032 * k)
            } else if t < 0.58 {
                // Stage 2: Mag Insert & Slap at t = 0.55
                let k = smoothstep((t - 0.22) / 0.36);
                let slap = if t > 0.53 {
                    let s = ((t - 0.53) / 0.05).clamp(0.0, 1.0);
                    (s * std::f32::consts::PI).sin() * 0.015
                } else {
                    0.0
                };
                (22.0 - 6.0 * k, 14.0 - 4.0 * k, -0.032 + slap)
            } else if t < 0.82 {
                // Stage 3: Bolt / Slide / Cylinder Rack (-10 deg cant around t=0.72)
                let k = smoothstep((t - 0.58) / 0.24);
                let cant = (k * std::f32::consts::PI).sin();
                (16.0 * (1.0 - k) - 10.0 * cant, 10.0 * (1.0 - k), -0.032 * (1.0 - 0.5 * k))
            } else {
                // Stage 4: Cubic ease-out settle back to hipfire
                let k = 1.0 - smoothstep((t - 0.82) / 0.18);
                (0.0, 0.0, -0.016 * k)
            };

            let mag_y = if t < 0.22 {
                -0.24 * smoothstep((t - 0.03) / 0.19)
            } else if t < 0.58 {
                let ins = smoothstep((t - 0.30) / 0.24);
                -0.24 * (1.0 - ins)
            } else {
                0.0
            };

            let bolt_z = if (0.60..=0.80).contains(&t) {
                let b = ((t - 0.60) / 0.20).clamp(0.0, 1.0);
                (b * std::f32::consts::PI).sin() * 0.072
            } else {
                0.0
            };

            let cyl_x = if weapon.active == WeaponId::Sheriff && (0.14..=0.78).contains(&t) {
                let c = if t < 0.28 {
                    smoothstep((t - 0.14) / 0.14)
                } else if t > 0.66 {
                    1.0 - smoothstep((t - 0.66) / 0.12)
                } else {
                    1.0
                };
                -0.044 * c
            } else {
                0.0
            };

            (
                t,
                roll_deg.to_radians(),
                pitch_deg.to_radians(),
                drop_y,
                Vec3::new(0.0, mag_y, 0.0),
                bolt_z,
                cyl_x,
            )
        } else {
            (0.0, 0.0, 0.0, 0.0, Vec3::ZERO, 0.0, 0.0)
        };

        ViewmodelPose {
            weapon: weapon.active,
            hidden: weapon.is_sniper_scoped(),
            show_muzzle_flash: self.muzzle_flash_frames > 0,
            recoil_kick_z: self.recoil_kick_z,
            recoil_pitch_rad: self.recoil_pitch_rad,
            sway_x: self.sway_x,
            sway_y: self.sway_y,
            strafe_roll_rad: self.strafe_roll_rad,
            ads_blend: self.ads_blend,
            reload_t,
            reload_tilt_roll_rad,
            reload_tilt_pitch_rad,
            reload_drop_y,
            mag_offset,
            bolt_offset_z,
            cyl_swing_x,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameConfig;
    use crate::input::ActionInputState;
    use crate::sim::hitbox::Aabb;
    use crate::sim::tick::TICK_DT_F32;

    #[test]
    fn deadzone_shots_have_zero_movement_error_and_running_shots_have_spread() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let bounds = Aabb::new(Vec3::new(-30.0, 0.0, -60.0), Vec3::new(30.0, 10.0, 30.0));
        let world = crate::sim::movement::MovementWorld {
            colliders: &[],
            bounds,
            policy: crate::sim::movement::MovementPolicy::FreeArena,
        };
        let mut player = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let mut wpn = WeaponController::new(WeaponId::Vandal, &cfg.weapons);
        let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);
        assert!(wpn.error_ring.is_empty());

        // Stationary shot (inside deadzone)
        let stationary = wpn
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .expect("fires");
        assert!(stationary.in_deadzone);
        assert_eq!(stationary.movement_error_deg, 0.0);
        assert!(
            (stationary.total_spread_deg - stationary.base_spread_deg).abs() < 1e-5
        );

        // Accelerate to full running speed
        let run_left = ActionInputState {
            move_left: true,
            ..Default::default()
        };
        for _ in 0..64 {
            player.step_tick(
                TICK_DT_F32,
                run_left,
                0.0,
                wpn.run_speed_multiplier(&cfg.weapons),
                &cfg.movement,
                world,
            );
            wpn.step_tick(TICK_DT_F32, &cfg.weapons);
        }
        let running = wpn
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .expect("fires");
        assert!(!running.in_deadzone);
        assert!(
            running.movement_error_deg >= 3.0,
            "expected large movement inaccuracy at full run, got {}",
            running.movement_error_deg
        );
        wpn.error_ring.push(ShootingErrorSample {
            movement_error_deg: running.movement_error_deg,
            firing_error_deg: running.firing_error_deg,
            in_deadzone: running.in_deadzone,
            hit: false,
            headshot: false,
        });
        assert_eq!(wpn.error_ring.len(), 1);
        wpn.error_ring.clear();
        assert!(wpn.error_ring.is_empty());
    }

    #[test]
    fn weapon_damage_matches_valorant_distance_bands_and_150_hp_rules() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let w = &cfg.weapons;

        // Vandal: 160 / 40 / 34 at any distance
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Vandal, HitZone::Head, 40.0, ArmorRule::Standard150, w),
            160.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Vandal, HitZone::Torso, 40.0, ArmorRule::Standard150, w),
            40.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Vandal, HitZone::Limb, 40.0, ArmorRule::Standard150, w),
            34.0
        );

        // Phantom: 156@10m, 140@25m (does NOT 1-tap 150 HP past 20m)
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Phantom, HitZone::Head, 10.0, ArmorRule::Standard150, w),
            156.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Phantom, HitZone::Head, 25.0, ArmorRule::Standard150, w),
            140.0
        );

        // Sheriff: 159@10m, 145@35m
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Sheriff, HitZone::Head, 10.0, ArmorRule::Standard150, w),
            159.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Sheriff, HitZone::Head, 35.0, ArmorRule::Standard150, w),
            145.0
        );

        // Operator: 255 / 150 / 120
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Operator, HitZone::Torso, 30.0, ArmorRule::Standard150, w),
            150.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Operator, HitZone::Limb, 30.0, ArmorRule::Standard150, w),
            120.0
        );
    }

    #[test]
    fn viewmodel_anim_tracks_kick_flash_locked_sway_and_sniper_hide() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let mut wpn = WeaponController::new(WeaponId::Vandal, &cfg.weapons);
        let mut anim = ViewmodelAnimState::default();

        // Locked & stationary produces strict zero sway
        let p0 = anim.step_frame(1.0 / 120.0, &wpn, 0.0, 0.0, true, None);
        assert_eq!(p0.sway_x, 0.0);
        assert_eq!(p0.sway_y, 0.0);
        assert_eq!(p0.strafe_roll_rad, 0.0);
        assert!(!p0.hidden);

        // Moving when unlocked creates smooth strafe sway/tilt
        let p_move = anim.step_frame(1.0 / 60.0, &wpn, 5.4, 5.4, false, None);
        assert!(p_move.sway_x.abs() > 0.0 || p_move.strafe_roll_rad.abs() > 0.0);

        // Shot kick & 2-frame flash
        anim.on_shot_fired(WeaponId::Sheriff);
        let p_shot = anim.step_frame(1.0 / 240.0, &wpn, 0.0, 0.0, true, None);
        assert!(p_shot.recoil_kick_z > 0.05);
        assert!(p_shot.recoil_pitch_rad > 0.08);
        assert!(p_shot.show_muzzle_flash);
        anim.consume_flash_frame();
        let p_shot2 = anim.step_frame(1.0 / 240.0, &wpn, 0.0, 0.0, true, None);
        assert!(p_shot2.show_muzzle_flash);
        anim.consume_flash_frame();
        let p_shot3 = anim.step_frame(1.0 / 240.0, &wpn, 0.0, 0.0, true, None);
        assert!(!p_shot3.show_muzzle_flash);

        // Operator hides 3D viewmodel when scoped in
        wpn.switch_weapon(WeaponId::Operator, &cfg.weapons, true);
        assert!(!anim.step_frame(1.0 / 120.0, &wpn, 0.0, 0.0, true, None).hidden);
        wpn.cycle_zoom(&cfg.weapons);
        assert!(anim.step_frame(1.0 / 120.0, &wpn, 0.0, 0.0, true, None).hidden);
    }

    #[test]
    fn reload_state_animates_progress_triggers_bounded_shake_and_restores_mag() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let player = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);
        let dt = 1.0 / 128.0;

        for (weapon, expected_dur) in [
            (WeaponId::Vandal, 2.50_f32),
            (WeaponId::Sheriff, 2.25_f32),
            (WeaponId::Operator, 3.70_f32),
        ] {
            let mut wpn = WeaponController::new(weapon, &cfg.weapons);
            wpn.infinite_ammo = false;
            let _ = wpn.try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons);
            wpn.start_reload(&cfg.weapons);
            assert!((wpn.reload_timer_sec - expected_dur).abs() < 0.01);

            let mut anim = ViewmodelAnimState::default();
            let mut shake = CameraShake::default();
            let mut max_pitch_shake = 0.0_f32;
            let mut max_roll_shake = 0.0_f32;
            let mut saw_mag_drop = false;
            let mut saw_bolt_kick = false;

            let total_ticks = (expected_dur * 128.0).ceil() as u32 + 2;
            for _ in 0..total_ticks {
                wpn.step_tick(dt, &cfg.weapons);
                let prog = wpn.reload_progress(&cfg.weapons);
                let pose = anim.step_frame(dt, &wpn, 0.0, 0.0, true, prog);
                let (sp, sr) = shake.step(dt, prog, true);
                max_pitch_shake = max_pitch_shake.max(sp.abs());
                max_roll_shake = max_roll_shake.max(sr.abs());
                if pose.mag_offset.y < -0.10 {
                    saw_mag_drop = true;
                }
                if pose.bolt_offset_z > 0.02 {
                    saw_bolt_kick = true;
                }
            }

            assert!(saw_mag_drop, "{weapon:?} must animate magazine drop");
            assert!(saw_bolt_kick, "{weapon:?} must animate bolt/rack");
            assert!(max_pitch_shake > 0.1 && max_pitch_shake <= 0.70);
            assert!(max_roll_shake > 0.1 && max_roll_shake <= 0.70);
            assert_eq!(
                wpn.ammo,
                weapon.config(&cfg.weapons).magazine_size.as_f32() as u32
            );
            assert!(wpn.try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons).is_some());
        }
    }

    #[test]
    fn operator_1_to_1_bolt_cycle_auto_rescope_and_manual_rescope_work() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let player = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);
        let mut wpn = WeaponController::new(WeaponId::Operator, &cfg.weapons);
        wpn.auto_rescope = true;
        wpn.infinite_ammo = true;
        wpn.cycle_zoom(&cfg.weapons);
        assert_eq!(wpn.zoom_tier, 1);

        // Fire 10 consecutive scoped shots at 1.70s intervals, verifying mid-bolt lock at 1.0s
        for shot_idx in 0..10 {
            let shot = wpn
                .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                .unwrap_or_else(|| panic!("Operator shot {shot_idx} should fire cleanly"));
            assert_eq!(shot.weapon, WeaponId::Operator);
            assert_eq!(wpn.zoom_tier, 0, "briefly drops scope during chambering");

            // Step 1.00s (128 ticks): auto-rescope finishes by ~0.30s, but shot must be blocked until 1.667s
            for _ in 0..128 {
                wpn.step_tick(TICK_DT_F32, &cfg.weapons);
            }
            assert_eq!(wpn.zoom_tier, 1, "auto-rescope must restore 2.5x zoom");
            assert!(
                wpn.try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                    .is_none(),
                "mid-bolt shot at 1.0s must be rejected"
            );

            // Finish remaining 0.70s (~90 ticks -> total 1.703s)
            for _ in 0..90 {
                wpn.step_tick(TICK_DT_F32, &cfg.weapons);
            }
        }

        // auto_rescope = false stays hipfire while still firing every 1.70s cleanly
        wpn.auto_rescope = false;
        wpn.zoom_tier = 1;
        assert!(wpn
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .is_some());
        for _ in 0..220 {
            wpn.step_tick(TICK_DT_F32, &cfg.weapons);
        }
        assert_eq!(wpn.zoom_tier, 0);
        assert!(wpn
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .is_some());

        // Infinite ammo OFF auto-reloads cleanly on 5th round (3.7s)
        let mut mag_wpn = WeaponController::new(WeaponId::Operator, &cfg.weapons);
        mag_wpn.infinite_ammo = false;
        for _ in 0..5 {
            for _ in 0..220 {
                mag_wpn.step_tick(TICK_DT_F32, &cfg.weapons);
            }
            assert!(mag_wpn
                .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                .is_some());
        }
        assert_eq!(mag_wpn.ammo, 0);
        assert!((mag_wpn.reload_timer_sec - 3.7).abs() < 0.05);
    }

    #[test]
    fn movement_error_bands_and_spread_cone_match_valorant_spec() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);
        let mut player = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let vandal = WeaponController::new(WeaponId::Vandal, &cfg.weapons);
        let v_max = player.max_run_speed(&cfg.movement, vandal.run_speed_multiplier(&cfg.weapons));

        player.vel.x = v_max * 0.27;
        assert_eq!(
            vandal.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons),
            0.0
        );
        player.vel.x = v_max * 0.28;
        assert!(vandal.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) > 0.0);
        player.vel.x = v_max * cfg.movement.walk_speed_ratio_of_run.as_f32();
        assert!(
            (vandal.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) - 3.0).abs()
                < 1e-4
        );
        player.crouched = true;
        player.vel.x = v_max * cfg.movement.crouch_speed_ratio_of_run.as_f32();
        assert!(
            (vandal.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) - 0.80).abs()
                < 1e-4
        );
        player.crouched = false;
        player.vel.x = v_max;
        assert!(
            (vandal.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) - 6.0).abs()
                < 1e-4
        );
        player.grounded = false;
        assert!(
            (vandal.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) - 10.0).abs()
                < 1e-4
        );

        // Exact 1:1 VALORANT movement max speeds across all weapons & stances (±0.005 m/s)
        let mut vandal_ads = WeaponController::new(WeaponId::Vandal, &cfg.weapons);
        vandal_ads.cycle_zoom(&cfg.weapons);
        let vandal_ads_max =
            player.max_run_speed(&cfg.movement, vandal_ads.run_speed_multiplier(&cfg.weapons));
        assert!((v_max - 5.400).abs() <= 0.005);
        assert!((vandal_ads_max - 4.104).abs() <= 0.005);

        let phantom = WeaponController::new(WeaponId::Phantom, &cfg.weapons);
        let phantom_max =
            player.max_run_speed(&cfg.movement, phantom.run_speed_multiplier(&cfg.weapons));
        assert!((phantom_max - 5.400).abs() <= 0.005);

        let sheriff = WeaponController::new(WeaponId::Sheriff, &cfg.weapons);
        let sheriff_max =
            player.max_run_speed(&cfg.movement, sheriff.run_speed_multiplier(&cfg.weapons));
        assert!((sheriff_max - 5.400).abs() <= 0.005);

        let walk_speed = v_max * cfg.movement.walk_speed_ratio_of_run.as_f32();
        let crouch_speed = v_max * cfg.movement.crouch_speed_ratio_of_run.as_f32();
        assert!((walk_speed - 2.970).abs() <= 0.005);
        assert!((crouch_speed - 2.376).abs() <= 0.005);

        // Operator tighter 15% deadzone & scoped 3.694 m/s speed
        player.grounded = true;
        let mut op = WeaponController::new(WeaponId::Operator, &cfg.weapons);
        let op_max = player.max_run_speed(&cfg.movement, op.run_speed_multiplier(&cfg.weapons));
        assert!((op_max - 5.130).abs() <= 0.005);
        op.cycle_zoom(&cfg.weapons);
        let op_scoped_max =
            player.max_run_speed(&cfg.movement, op.run_speed_multiplier(&cfg.weapons));
        assert!((op_scoped_max - 3.694).abs() <= 0.005);
        // Operator deadzone remains 15% of 5.130 m/s even while scoped
        player.vel.x = op_max * 0.145;
        assert_eq!(
            op.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons),
            0.0
        );
        player.vel.x = op_max * 0.16;
        assert!(op.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) >= 7.5);

        // 500 running Vandal shots at a 20m head target (r = 0.11m) deviate realistically (not laser)
        let mut run_wpn = WeaponController::new(WeaponId::Vandal, &cfg.weapons);
        player.vel.x = v_max;
        let head_center = Vec3::new(0.0, 1.64, -20.0);
        let eye = Vec3::new(0.0, 1.64, 0.0);
        let mut run_hits = 0_u32;
        for _ in 0..500 {
            run_wpn.fire_cooldown_sec = 0.0;
            run_wpn.firing_error_deg = 0.0;
            let s = run_wpn
                .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                .expect("fires");
            if crate::sim::hitbox::intersect_ray_sphere(eye, s.ray_dir, head_center, 0.11, 50.0)
                .is_some()
            {
                run_hits += 1;
            }
        }
        assert!(
            run_hits < 45,
            "500 full-run Vandal shots at 20m head should mostly miss due to +5.0° cone, got {run_hits} hits"
        );
    }
}
