use glam::Vec3;

use crate::config::{MovementConfig, WeaponConfig, WeaponsConfig};
use crate::sim::hitbox::HitZone;
use crate::sim::movement::PlayerMovementState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WeaponId {
    Rifle,
    Awp,
    Scout,
    Karambit,
}

impl WeaponId {
    /// Selectable Slot 1 primary weapons in the PLAY lobby.
    pub const PRIMARY_ALL: [Self; 3] = [Self::Rifle, Self::Awp, Self::Scout];
    /// All renderable/playable weapons across Slots 1 & 3.
    pub const ALL: [Self; 4] = [Self::Rifle, Self::Awp, Self::Scout, Self::Karambit];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rifle => "Rifle",
            Self::Awp => "AWP",
            Self::Scout => "Scout",
            Self::Karambit => "Karambit",
        }
    }

    /// Parses canonical or legacy weapon names (including SQLite rows from v1–v6).
    #[must_use]
    pub fn from_db_str(raw: &str) -> Option<Self> {
        match raw.trim() {
            "Rifle" | "Vandal" | "Phantom" | "Sheriff" => Some(Self::Rifle),
            "AWP" | "Awp" | "Operator" => Some(Self::Awp),
            "Scout" => Some(Self::Scout),
            "Karambit" => Some(Self::Karambit),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_automatic(self) -> bool {
        false
    }

    #[must_use]
    pub const fn is_sniper(self) -> bool {
        matches!(self, Self::Awp | Self::Scout)
    }

    #[must_use]
    pub const fn is_melee(self) -> bool {
        matches!(self, Self::Karambit)
    }

    #[must_use]
    pub const fn max_zoom_tiers(self) -> u8 {
        match self {
            Self::Awp => 3,
            Self::Rifle | Self::Scout => 2,
            Self::Karambit => 1,
        }
    }

    #[must_use]
    pub fn config(self, weapons: &WeaponsConfig) -> &WeaponConfig {
        match self {
            Self::Rifle => &weapons.rifle,
            Self::Awp => &weapons.awp,
            Self::Scout => &weapons.scout,
            Self::Karambit => &weapons.karambit,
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
    pub was_scoped: bool,
}

/// Complete weapon recoil, spread, zoom, slot-switching, bolt-cycle, magazine, and damage controller.
#[derive(Debug, Clone)]
pub struct WeaponController {
    pub primary_weapon: WeaponId,
    pub active: WeaponId,
    pub current_slot: u8,
    pub last_slot: u8,
    pub ammo: u32,
    pub fire_cooldown_sec: f32,
    pub primary_fire_cooldown_sec: f32,
    pub karambit_slash_sec: f32,
    pub reload_timer_sec: f32,
    pub equip_timer_sec: f32,
    pub bolt_cycle_sec: f32,
    pub bolt_total_sec: f32,
    pub was_scoped_bolt: bool,
    pub time_since_last_shot_sec: f32,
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
        let primary_weapon = if initial.is_melee() {
            WeaponId::Rifle
        } else {
            initial
        };
        let mag = primary_weapon.config(weapons).magazine_size.as_f32() as u32;
        Self {
            primary_weapon,
            active: initial,
            current_slot: if initial.is_melee() { 3 } else { 1 },
            last_slot: if initial.is_melee() { 1 } else { 3 },
            ammo: mag,
            fire_cooldown_sec: 0.0,
            primary_fire_cooldown_sec: 0.0,
            karambit_slash_sec: 0.0,
            reload_timer_sec: 0.0,
            equip_timer_sec: if initial.is_melee() {
                initial.config(weapons).equip_time_sec.as_f32()
            } else {
                0.0
            },
            bolt_cycle_sec: 0.0,
            bolt_total_sec: 0.0,
            was_scoped_bolt: false,
            time_since_last_shot_sec: 10.0,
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
        if next.is_melee() {
            let _ = self.equip_slot(3, weapons);
            if instant {
                self.equip_timer_sec = 0.0;
            }
            return;
        }
        if self.primary_weapon == next && self.current_slot == 1 && !instant {
            return;
        }
        self.primary_weapon = next;
        self.active = next;
        self.current_slot = 1;
        self.last_slot = 3;
        let cfg = next.config(weapons);
        self.ammo = cfg.magazine_size.as_f32() as u32;
        self.fire_cooldown_sec = 0.0;
        self.primary_fire_cooldown_sec = 0.0;
        self.karambit_slash_sec = 0.0;
        self.reload_timer_sec = 0.0;
        self.equip_timer_sec = if instant { 0.0 } else { cfg.equip_time_sec.as_f32() * 0.35 };
        self.bolt_cycle_sec = 0.0;
        self.bolt_total_sec = 0.0;
        self.was_scoped_bolt = false;
        self.time_since_last_shot_sec = 10.0;
        self.unscope_timer_sec = 0.0;
        self.pending_rescope_tier = None;
        self.firing_error_deg = 0.0;
        self.recoil_pitch_deg = 0.0;
        self.recoil_yaw_deg = 0.0;
        self.zoom_tier = 0;
        self.burst_count = 0;
    }

    /// Equips tactical slot `1` (selected primary gun) or `3` (Karambit); `2` is unassigned (no-op).
    pub fn equip_slot(&mut self, slot: u8, weapons: &WeaponsConfig) -> Option<WeaponId> {
        match slot {
            1 => {
                if self.current_slot == 1 && self.active == self.primary_weapon {
                    return None;
                }
                self.last_slot = self.current_slot;
                self.current_slot = 1;
                self.active = self.primary_weapon;
                self.zoom_tier = 0;
                self.unscope_timer_sec = 0.0;
                self.pending_rescope_tier = None;
                self.bolt_cycle_sec = 0.0;
                self.bolt_total_sec = 0.0;
                self.was_scoped_bolt = false;
                self.karambit_slash_sec = 0.0;
                self.recoil_pitch_deg = 0.0;
                self.recoil_yaw_deg = 0.0;
                self.equip_timer_sec = self.primary_weapon.config(weapons).equip_time_sec.as_f32();
                self.fire_cooldown_sec = self.primary_fire_cooldown_sec;
                Some(self.active)
            }
            3 => {
                if self.current_slot == 3 && self.active == WeaponId::Karambit {
                    return None;
                }
                self.last_slot = self.current_slot;
                self.current_slot = 3;
                self.active = WeaponId::Karambit;
                self.zoom_tier = 0;
                self.unscope_timer_sec = 0.0;
                self.pending_rescope_tier = None;
                self.bolt_cycle_sec = 0.0;
                self.bolt_total_sec = 0.0;
                self.was_scoped_bolt = false;
                self.reload_timer_sec = 0.0;
                self.recoil_pitch_deg = 0.0;
                self.recoil_yaw_deg = 0.0;
                self.karambit_slash_sec = 0.0;
                self.equip_timer_sec = WeaponId::Karambit.config(weapons).equip_time_sec.as_f32();
                self.fire_cooldown_sec = 0.0;
                Some(WeaponId::Karambit)
            }
            _ => None,
        }
    }

    /// Toggles immediately between Slot `1` (Primary) and Slot `3` (Karambit).
    pub fn quick_switch(&mut self, weapons: &WeaponsConfig) -> Option<WeaponId> {
        let next_slot = if self.current_slot == 3 { 1 } else { 3 };
        self.equip_slot(next_slot, weapons)
    }

    pub fn cycle_zoom(&mut self, weapons: &WeaponsConfig) {
        self.unscope_timer_sec = 0.0;
        self.pending_rescope_tier = None;
        self.was_scoped_bolt = false;
        if self.active.is_melee() || self.reload_timer_sec > 0.0 {
            self.zoom_tier = 0;
            return;
        }
        let cfg = self.active.config(weapons);
        if cfg.zoom_factor.value <= 1.0001 {
            self.zoom_tier = 0;
            return;
        }
        self.zoom_tier = (self.zoom_tier + 1) % self.active.max_zoom_tiers().max(1);
    }

    /// Applies optional Hold-to-Scope behavior (respecting bolt-action post-shot unscope rack).
    pub fn apply_hold_zoom(&mut self, ads_held: bool, weapons: &WeaponsConfig) {
        if !self.hold_to_scope {
            return;
        }
        let cfg = self.active.config(weapons);
        if self.active.is_melee() || cfg.zoom_factor.value <= 1.0001 || self.reload_timer_sec > 0.0 {
            self.zoom_tier = 0;
            return;
        }
        if !ads_held {
            self.zoom_tier = 0;
            self.pending_rescope_tier = None;
            return;
        }
        let in_bolt_unscope = self.was_scoped_bolt
            && self.bolt_progress().is_some_and(|t| (0.12..0.84).contains(&t));
        if self.unscope_timer_sec <= 0.0 && !in_bolt_unscope && self.zoom_tier == 0 {
            self.zoom_tier = 1;
        }
    }

    /// Normalized bolt-action rack progress (`0.0..=1.0`) across AWP (`1.35 s`) / Scout (`0.75 s`) cycles.
    #[must_use]
    pub fn bolt_progress(&self) -> Option<f32> {
        if !self.active.is_sniper() || self.bolt_cycle_sec <= 0.0 || self.bolt_total_sec <= 0.0 {
            return None;
        }
        Some((1.0 - self.bolt_cycle_sec / self.bolt_total_sec).clamp(0.0, 1.0))
    }

    /// Smooth 2D sniper scope overlay alpha: fades smoothly out on `t = 0.12..0.24`, transparent `0.24..0.84` so 3D bolt rack is visible.
    #[must_use]
    pub fn scope_overlay_alpha(&self) -> f32 {
        if self.is_sniper_scoped() {
            if self.was_scoped_bolt
                && let Some(t) = self.bolt_progress()
                && t >= 0.12
            {
                return 0.0;
            }
            return 1.0;
        }
        if self.was_scoped_bolt
            && let Some(t) = self.bolt_progress()
            && (0.12..0.24).contains(&t)
        {
            return 1.0 - smoothstep((t - 0.12) / 0.12);
        }
        0.0
    }

    /// Sniper bolt-cycle normalized readiness (`None` for non-snipers, `0.0..=1.0` for AWP / Scout).
    #[must_use]
    pub fn bolt_ready_fraction(&self, weapons: &WeaponsConfig) -> Option<f32> {
        if !self.active.is_sniper() {
            return None;
        }
        if self.primary_fire_cooldown_sec <= 0.0 {
            return Some(1.0);
        }
        let cycle = 1.0 / self.active.config(weapons).fire_rate_rps.as_f32().max(0.1);
        Some((1.0 - self.primary_fire_cooldown_sec / cycle).clamp(0.0, 1.0))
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
        if self.active.is_melee() {
            return;
        }
        let max_ammo = self.active.config(weapons).magazine_size.as_f32() as u32;
        let allow_manual_infinite = self.infinite_ammo && self.reload_timer_sec <= 0.0;
        if (self.ammo < max_ammo && self.reload_timer_sec <= 0.0) || allow_manual_infinite {
            self.reload_timer_sec = self.active.config(weapons).reload_time_sec.as_f32();
            self.zoom_tier = 0;
            self.unscope_timer_sec = 0.0;
            self.pending_rescope_tier = None;
            self.was_scoped_bolt = false;
        }
    }

    #[must_use]
    pub fn reload_progress(&self, weapons: &WeaponsConfig) -> Option<f32> {
        if self.reload_timer_sec <= 0.0 || self.active.is_melee() {
            return None;
        }
        let dur = self.active.config(weapons).reload_time_sec.as_f32().max(0.1);
        Some((1.0 - self.reload_timer_sec / dur).clamp(0.0, 1.0))
    }

    pub fn instant_refill(&mut self, weapons: &WeaponsConfig) {
        self.ammo = self.primary_weapon.config(weapons).magazine_size.as_f32() as u32;
        self.reload_timer_sec = 0.0;
    }

    /// Attempts a tactile Karambit melee slash without affecting gun accuracy or shot counters.
    pub fn try_slash(&mut self, just_pressed: bool, _weapons: &WeaponsConfig) -> bool {
        if !self.active.is_melee() || !just_pressed || self.karambit_slash_sec > 0.02 {
            return false;
        }
        self.karambit_slash_sec = 0.32;
        true
    }

    /// Steps weapon cooldowns, reload timers, sniper bolt window + auto-rescope, and recoil recovery at 128 Hz.
    pub fn step_tick(&mut self, dt: f32, weapons: &WeaponsConfig) {
        self.primary_fire_cooldown_sec = (self.primary_fire_cooldown_sec - dt).max(0.0);
        self.time_since_last_shot_sec += dt;
        self.equip_timer_sec = (self.equip_timer_sec - dt).max(0.0);
        self.karambit_slash_sec = (self.karambit_slash_sec - dt).max(0.0);
        self.fire_cooldown_sec = if self.active.is_melee() {
            0.0
        } else {
            self.primary_fire_cooldown_sec
        };

        if self.bolt_cycle_sec > 0.0 {
            self.bolt_cycle_sec = (self.bolt_cycle_sec - dt).max(0.0);
        }

        if self.reload_timer_sec > 0.0 {
            self.reload_timer_sec = (self.reload_timer_sec - dt).max(0.0);
            if self.reload_timer_sec <= 0.0 {
                self.ammo = self.active.config(weapons).magazine_size.as_f32() as u32;
            }
        }

        if self.active.is_sniper() && self.was_scoped_bolt && self.bolt_total_sec > 0.0 {
            let t = if self.bolt_cycle_sec <= 0.0 {
                1.0
            } else {
                (1.0 - self.bolt_cycle_sec / self.bolt_total_sec).clamp(0.0, 1.0)
            };
            if (0.12..0.84).contains(&t) && self.zoom_tier > 0 {
                // Smooth scope drop so 3D bolt rack is visible in-hand during Stage 2.
                self.zoom_tier = 0;
            }
            if t >= 0.84 && self.reload_timer_sec <= 0.0 {
                if self.auto_rescope
                    && let Some(tier) = self.pending_rescope_tier.take()
                {
                    self.zoom_tier = tier;
                }
                if self.bolt_cycle_sec <= 0.0 {
                    self.was_scoped_bolt = false;
                }
            }
        } else if self.unscope_timer_sec > 0.0 {
            self.unscope_timer_sec = (self.unscope_timer_sec - dt).max(0.0);
            if self.unscope_timer_sec <= 0.0 && self.reload_timer_sec <= 0.0
                && let Some(tier) = self.pending_rescope_tier.take()
                && self.active.is_sniper()
                && self.auto_rescope
            {
                self.zoom_tier = tier;
            }
        }

        let cfg = self.active.config(weapons);
        let rec_time = cfg.recoil_recovery_sec.as_f32().max(0.05);
        if self.time_since_last_shot_sec >= rec_time || self.primary_fire_cooldown_sec <= 0.0 {
            self.firing_error_deg = 0.0;
            self.burst_count = 0;
        } else if self.fire_cooldown_sec <= 0.01 {
            let err_decay = (-dt * (4.2 / rec_time)).exp();
            self.firing_error_deg *= err_decay;
            if self.firing_error_deg < 0.005 {
                self.firing_error_deg = 0.0;
                self.burst_count = 0;
            }
        }

        // Visual recoil resets cleanly inside each gun's cycle so subsequent scoped/paced aim is dead-still.
        let recoil_rate = match self.active {
            WeaponId::Awp => Some(14.0_f32),
            WeaponId::Scout => Some(24.0_f32),
            WeaponId::Rifle => Some(68.0_f32),
            WeaponId::Karambit => None,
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

    /// Computes live movement error in degrees: strictly `0.0` when stationary or inside deadzone.
    #[must_use]
    pub fn current_movement_error_deg(
        &self,
        player: &PlayerMovementState,
        move_cfg: &MovementConfig,
        weapons: &WeaponsConfig,
    ) -> f32 {
        if self.active.is_melee() {
            return 0.0;
        }
        let hipfire_mult = self.hipfire_run_speed_multiplier(weapons);
        let w_cfg = self.active.config(weapons);
        if !player.grounded {
            return w_cfg.air_error_deg.as_f32();
        }
        let speed = player.horizontal_speed();
        let max_run = player.max_run_speed(move_cfg, hipfire_mult);
        let deadzone_ratio = w_cfg.deadzone_speed_ratio.as_f32();
        if speed <= 1e-4 || speed <= max_run * deadzone_ratio + 1e-4 {
            return 0.0;
        }
        let speed_ratio = speed / max_run.max(0.01);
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
        if self.active.is_melee() {
            return None;
        }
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
        let fire_interval = 1.0 / rps.max(0.1);
        if self.time_since_last_shot_sec >= fire_interval - 1e-3
            || self.time_since_last_shot_sec >= cfg.recoil_recovery_sec.as_f32()
        {
            self.firing_error_deg = 0.0;
            self.burst_count = 0;
        }

        self.fire_cooldown_sec = fire_interval;
        self.primary_fire_cooldown_sec = fire_interval;
        self.time_since_last_shot_sec = 0.0;
        if !self.infinite_ammo {
            self.ammo -= 1;
        }

        let was_scoped = self.zoom_tier > 0;
        let in_deadzone = self.is_player_in_deadzone(player, move_cfg, weapons);
        let movement_error_deg = self.current_movement_error_deg(player, move_cfg, weapons);
        let crouch_mult = if player.crouched {
            cfg.crouch_spread_multiplier.as_f32()
        } else {
            1.0
        };
        let base_spread_deg = if was_scoped {
            cfg.ads_first_shot_inaccuracy_deg.as_f32() * crouch_mult
        } else {
            cfg.first_shot_inaccuracy_deg.as_f32() * crouch_mult
        };
        let pre_shot_firing_err = self.firing_error_deg * crouch_mult;
        let total_spread_deg = base_spread_deg + movement_error_deg + pre_shot_firing_err;

        // Sample uniform angular perturbation inside spread cone (exact direction when spread == 0.0)
        let (forward, right, up) = basis;
        let ray_dir = if total_spread_deg <= 1e-6 {
            forward
        } else {
            let angle_rad = total_spread_deg.to_radians() * self.rng.next_f32().sqrt();
            let theta = self.rng.next_f32() * std::f32::consts::TAU;
            (forward
                + right * (angle_rad.sin() * theta.cos())
                + up * (angle_rad.sin() * theta.sin()))
            .normalize()
        };

        // Update recoil & firing error for subsequent shots
        self.burst_count = self.burst_count.saturating_add(1);
        let err_step = cfg.firing_error_per_shot_deg.as_f32();
        let err_max = cfg.max_firing_error_deg.as_f32();
        if err_step > 0.0 {
            self.firing_error_deg = (self.firing_error_deg + err_step).min(err_max);
        }

        let kick = f64::from(cfg.recoil_pitch_kick_deg.as_f32() * crouch_mult).max(0.0);
        self.recoil_pitch_deg = if self.active == WeaponId::Rifle {
            kick.min(1.0)
        } else {
            (self.recoil_pitch_deg + kick).clamp(0.0, 9.0)
        };

        if self.active.is_sniper() {
            self.bolt_cycle_sec = fire_interval;
            self.bolt_total_sec = fire_interval;
            if was_scoped {
                self.was_scoped_bolt = true;
                self.pending_rescope_tier = if self.auto_rescope {
                    Some(self.zoom_tier)
                } else {
                    None
                };
            } else {
                self.was_scoped_bolt = false;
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
            was_scoped,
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
    pub draw_offset_y: f32,
    pub draw_pitch_rad: f32,
    pub reload_t: f32,
    pub reload_tilt_roll_rad: f32,
    pub reload_tilt_pitch_rad: f32,
    pub reload_drop_y: f32,
    pub mag_offset: Vec3,
    pub bolt_offset_z: f32,
    pub bolt_roll_rad: f32,
    pub bolt_handle_rot_rad: f32,
    pub karambit_pullout_t: f32,
    pub karambit_slash_t: f32,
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
    last_bolt_t: Option<f32>,
    fast_decay_active: bool,
}

impl CameraShake {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Transient reload / bolt camera-shake pitch offset in degrees (`0.0` when settled).
    #[must_use]
    pub fn shake_pitch_offset(&self) -> f32 {
        self.pitch_offset_deg
    }

    /// Advances damped camera shake (`<= 0.70 deg`) from reload beat crossings.
    pub fn step(&mut self, dt_sec: f32, reload_progress: Option<f32>, enabled: bool) -> (f32, f32) {
        self.step_with_tactical(dt_sec, reload_progress, None, enabled)
    }

    /// Advances damped camera shake across reload beats and sniper bolt-action tactile cues.
    pub fn step_with_tactical(
        &mut self,
        dt_sec: f32,
        reload_progress: Option<f32>,
        bolt_progress: Option<f32>,
        enabled: bool,
    ) -> (f32, f32) {
        if !enabled {
            self.reset();
            return (0.0, 0.0);
        }
        let dt = dt_sec.clamp(0.0, 0.1);
        let prev_pitch = self.pitch_offset_deg;
        let prev_roll = self.roll_offset_deg;
        let rate = if self.fast_decay_active { 68.0 } else { 21.0 };
        let decay = (-dt * rate).exp();
        self.pitch_offset_deg *= decay;
        self.roll_offset_deg *= decay;

        if let Some(t) = reload_progress {
            self.fast_decay_active = false;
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

        if let Some(bt) = bolt_progress {
            let prev_b = self.last_bolt_t.unwrap_or(0.0);
            if prev_b < 0.62 && bt >= 0.62 {
                // Subtle tactile chamber-lock bump (< 0.25 deg) settling cleanly before t=0.84 rescope.
                self.pitch_offset_deg += 0.22;
                self.roll_offset_deg -= 0.18;
                self.fast_decay_active = true;
            }
            self.last_bolt_t = Some(bt);
        } else {
            self.last_bolt_t = None;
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
        if self.pitch_offset_deg == 0.0 && self.roll_offset_deg == 0.0 && reload_progress.is_none() {
            self.fast_decay_active = false;
        }
        (self.pitch_offset_deg, self.roll_offset_deg)
    }
}

/// Zero-allocation first-person viewmodel animation state (kickback, flash, sway, bolt-action, Karambit spin, reload).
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
    pub karambit_pullout_t: f32,
    pub karambit_slash_t: f32,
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
            WeaponId::Rifle => (0.048, 0.052),
            WeaponId::Awp => (0.115, 0.105),
            WeaponId::Scout => (0.088, 0.085),
            WeaponId::Karambit => (0.0, 0.0),
        };
        self.recoil_kick_z = (self.recoil_kick_z + kick_z).min(0.14);
        self.recoil_pitch_rad = (self.recoil_pitch_rad + kick_pitch).min(0.24);
        if !weapon.is_melee() {
            self.muzzle_flash_frames = 2;
        }
    }

    pub fn consume_flash_frame(&mut self) {
        self.muzzle_flash_frames = self.muzzle_flash_frames.saturating_sub(1);
    }

    /// Advances smooth viewmodel spring/sway/bolt/Karambit/reload state and outputs a frame pose snapshot.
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

        // Karambit 0.55s pullout spin + 0.32s diagonal slash vs gun 0.55s draw settle
        let (draw_offset_y, draw_pitch_rad) = if weapon.active.is_melee() {
            self.karambit_pullout_t = if weapon.equip_timer_sec > 0.0 {
                (1.0 - weapon.equip_timer_sec / 0.55).clamp(0.0, 1.0)
            } else {
                1.0
            };
            self.karambit_slash_t = if weapon.karambit_slash_sec > 0.0 {
                (1.0 - weapon.karambit_slash_sec / 0.32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (0.0, 0.0)
        } else {
            self.karambit_pullout_t = 0.0;
            self.karambit_slash_t = 0.0;
            let draw_k = if weapon.equip_timer_sec > 0.0 {
                smoothstep((weapon.equip_timer_sec / 0.55).clamp(0.0, 1.0))
            } else {
                0.0
            };
            (-0.14 * draw_k, -0.26 * draw_k)
        };

        // 3-Stage Procedural Bolt-Action Animation (AWP 1.35s / Scout 0.75s)
        let (bolt_kick_z, bolt_kick_pitch, bolt_roll_rad, bolt_handle_rot_rad, bolt_slide_z) =
            if let Some(t) = weapon.bolt_progress() {
                // Stage 1 (0.00-0.18): Recoil kick -Z and +6 deg pitch
                let k1 = if t < 0.06 {
                    smoothstep(t / 0.06)
                } else if t < 0.18 {
                    1.0 - smoothstep((t - 0.06) / 0.12)
                } else {
                    0.0
                };
                // Stage 2 (0.18-0.76): +14 deg cant inward + 65 deg bolt unlock + 0.14 slide + settle
                let cant_k = if t < 0.18 {
                    0.0
                } else if t < 0.28 {
                    smoothstep((t - 0.18) / 0.10)
                } else if t < 0.68 {
                    1.0
                } else if t < 0.76 {
                    1.0 - smoothstep((t - 0.68) / 0.08)
                } else {
                    0.0
                };
                let handle_k = if t < 0.18 {
                    0.0
                } else if t < 0.32 {
                    smoothstep((t - 0.18) / 0.14)
                } else if t < 0.52 {
                    1.0
                } else if t < 0.70 {
                    1.0 - smoothstep((t - 0.52) / 0.18)
                } else {
                    0.0
                };
                let slide_k = if t < 0.32 {
                    0.0
                } else if t < 0.52 {
                    smoothstep((t - 0.32) / 0.20)
                } else if t < 0.70 {
                    1.0 - smoothstep((t - 0.52) / 0.18)
                } else {
                    0.0
                };
                // Stage 3 (0.70-1.00): smooth cubic ease back to ready pose
                let settle_bump = if t >= 0.70 {
                    let s = (t - 0.70) / 0.30;
                    -(s * std::f32::consts::PI).sin() * 0.015
                } else {
                    0.0
                };
                (
                    0.095 * k1,
                    6.0_f32.to_radians() * k1 + settle_bump,
                    14.0_f32.to_radians() * cant_k,
                    65.0_f32.to_radians() * handle_k,
                    0.14 * slide_k,
                )
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0)
            };

        let (
            reload_t,
            reload_tilt_roll_rad,
            reload_tilt_pitch_rad,
            reload_drop_y,
            mag_offset,
            reload_bolt_z,
        ) = if let Some(t) = reload_progress {
            let t = t.clamp(0.0, 1.0);
            let (roll_deg, pitch_deg, drop_y) = if t < 0.22 {
                let k = smoothstep(t / 0.22);
                (22.0 * k, 14.0 * k, -0.032 * k)
            } else if t < 0.58 {
                let k = smoothstep((t - 0.22) / 0.36);
                let slap = if t > 0.53 {
                    let s = ((t - 0.53) / 0.05).clamp(0.0, 1.0);
                    (s * std::f32::consts::PI).sin() * 0.015
                } else {
                    0.0
                };
                (22.0 - 6.0 * k, 14.0 - 4.0 * k, -0.032 + slap)
            } else if t < 0.82 {
                let k = smoothstep((t - 0.58) / 0.24);
                let cant = (k * std::f32::consts::PI).sin();
                (16.0 * (1.0 - k) - 10.0 * cant, 10.0 * (1.0 - k), -0.032 * (1.0 - 0.5 * k))
            } else {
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

            (
                t,
                roll_deg.to_radians(),
                pitch_deg.to_radians(),
                drop_y,
                Vec3::new(0.0, mag_y, 0.0),
                bolt_z,
            )
        } else {
            (0.0, 0.0, 0.0, 0.0, Vec3::ZERO, 0.0)
        };

        ViewmodelPose {
            weapon: weapon.active,
            hidden: weapon.is_sniper_scoped() && weapon.scope_overlay_alpha() > 0.01,
            show_muzzle_flash: self.muzzle_flash_frames > 0 && !weapon.active.is_melee(),
            recoil_kick_z: (self.recoil_kick_z + bolt_kick_z).min(0.16),
            recoil_pitch_rad: (self.recoil_pitch_rad + bolt_kick_pitch).min(0.28),
            sway_x: self.sway_x,
            sway_y: self.sway_y,
            strafe_roll_rad: self.strafe_roll_rad,
            ads_blend: self.ads_blend,
            draw_offset_y,
            draw_pitch_rad,
            reload_t,
            reload_tilt_roll_rad,
            reload_tilt_pitch_rad,
            reload_drop_y,
            mag_offset,
            bolt_offset_z: reload_bolt_z + bolt_slide_z,
            bolt_roll_rad,
            bolt_handle_rot_rad,
            karambit_pullout_t: self.karambit_pullout_t,
            karambit_slash_t: self.karambit_slash_t,
            cyl_swing_x: 0.0,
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
        let mut wpn = WeaponController::new(WeaponId::Rifle, &cfg.weapons);
        let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);
        assert!(wpn.error_ring.is_empty());

        // Stationary shot (inside deadzone)
        let stationary = wpn
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .expect("fires");
        assert!(stationary.in_deadzone);
        assert_eq!(stationary.movement_error_deg, 0.0);
        assert_eq!(stationary.firing_error_deg, 0.0);
        assert_eq!(stationary.total_spread_deg, 0.0);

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
    fn stationary_paced_shots_produce_exact_zero_error_across_all_weapons() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let player = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);

        // 1. Rifle paced taps at 0.20 s (> 0.18 s cycle) yield strict 0.00 deg error
        let mut rifle = WeaponController::new(WeaponId::Rifle, &cfg.weapons);
        for _ in 0..5 {
            let shot = rifle
                .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                .expect("rifle tap fires");
            assert_eq!(shot.movement_error_deg, 0.0);
            assert_eq!(shot.firing_error_deg, 0.0);
            assert_eq!(shot.base_spread_deg, 0.0);
            assert_eq!(shot.total_spread_deg, 0.0);
            assert_eq!(shot.ray_dir, Vec3::NEG_Z);
            for _ in 0..26 {
                rifle.step_tick(TICK_DT_F32, &cfg.weapons);
            }
        }

        // 2. Scoped AWP yields strict 0.00 deg error at both 2.5x and 5.0x
        let mut awp = WeaponController::new(WeaponId::Awp, &cfg.weapons);
        awp.cycle_zoom(&cfg.weapons);
        let shot_2_5x = awp
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .expect("awp 2.5x fires");
        assert!(shot_2_5x.was_scoped);
        assert_eq!(shot_2_5x.movement_error_deg, 0.0);
        assert_eq!(shot_2_5x.firing_error_deg, 0.0);
        assert_eq!(shot_2_5x.total_spread_deg, 0.0);

        // 3. Scout yields strict 0.00 deg scoped and tight 0.15 deg hipfire
        let mut scout = WeaponController::new(WeaponId::Scout, &cfg.weapons);
        let hip_shot = scout
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .expect("scout hip fires");
        assert!(!hip_shot.was_scoped);
        assert_eq!(hip_shot.movement_error_deg, 0.0);
        assert_eq!(hip_shot.firing_error_deg, 0.0);
        assert!((hip_shot.base_spread_deg - 0.15).abs() < 1e-4);

        for _ in 0..100 {
            scout.step_tick(TICK_DT_F32, &cfg.weapons);
        }
        scout.cycle_zoom(&cfg.weapons);
        let scoped_scout = scout
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .expect("scout scoped fires");
        assert!(scoped_scout.was_scoped);
        assert_eq!(scoped_scout.total_spread_deg, 0.0);
    }

    #[test]
    fn weapon_damage_matches_valorant_distance_bands_and_150_hp_rules() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let w = &cfg.weapons;

        // Rifle (Guardian-style single tap): 195 / 65 / 49
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Rifle, HitZone::Head, 40.0, ArmorRule::Standard150, w),
            195.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Rifle, HitZone::Torso, 40.0, ArmorRule::Standard150, w),
            65.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Rifle, HitZone::Limb, 40.0, ArmorRule::Standard150, w),
            49.0
        );

        // AWP: 255 / 150 / 120
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Awp, HitZone::Head, 30.0, ArmorRule::Standard150, w),
            255.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Awp, HitZone::Torso, 30.0, ArmorRule::Standard150, w),
            150.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Awp, HitZone::Limb, 30.0, ArmorRule::Standard150, w),
            120.0
        );

        // Scout: 202 / 101 / 85
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Scout, HitZone::Head, 30.0, ArmorRule::Standard150, w),
            202.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Scout, HitZone::Torso, 30.0, ArmorRule::Standard150, w),
            101.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Scout, HitZone::Limb, 30.0, ArmorRule::Standard150, w),
            85.0
        );

        // Karambit: 150 / 75 / 50
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Karambit, HitZone::Head, 2.0, ArmorRule::Standard150, w),
            150.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Karambit, HitZone::Torso, 2.0, ArmorRule::Standard150, w),
            75.0
        );
        assert_eq!(
            WeaponController::damage_for_hit(WeaponId::Karambit, HitZone::Limb, 2.0, ArmorRule::Standard150, w),
            50.0
        );
    }

    #[test]
    fn viewmodel_anim_tracks_kick_flash_locked_sway_and_sniper_hide() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let mut wpn = WeaponController::new(WeaponId::Rifle, &cfg.weapons);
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
        anim.on_shot_fired(WeaponId::Rifle);
        let p_shot = anim.step_frame(1.0 / 240.0, &wpn, 0.0, 0.0, true, None);
        assert!(p_shot.recoil_kick_z > 0.04);
        assert!(p_shot.recoil_pitch_rad > 0.04);
        assert!(p_shot.show_muzzle_flash);
        anim.consume_flash_frame();
        let p_shot2 = anim.step_frame(1.0 / 240.0, &wpn, 0.0, 0.0, true, None);
        assert!(p_shot2.show_muzzle_flash);
        anim.consume_flash_frame();
        let p_shot3 = anim.step_frame(1.0 / 240.0, &wpn, 0.0, 0.0, true, None);
        assert!(!p_shot3.show_muzzle_flash);

        // AWP hides 3D viewmodel when scoped in
        wpn.switch_weapon(WeaponId::Awp, &cfg.weapons, true);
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
            (WeaponId::Rifle, 2.50_f32),
            (WeaponId::Scout, 2.40_f32),
            (WeaponId::Awp, 3.70_f32),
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
    fn awp_and_scout_bolt_cycles_quick_switch_and_karambit_pullout_work() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let player = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);
        let mut wpn = WeaponController::new(WeaponId::Awp, &cfg.weapons);
        wpn.auto_rescope = true;
        wpn.infinite_ammo = true;
        assert_eq!(WeaponId::Awp.max_zoom_tiers(), 3);
        wpn.cycle_zoom(&cfg.weapons);
        assert_eq!(wpn.zoom_tier, 1);

        // Verify 1.35 s bolt cycle + visible viewmodel cant/slide + smooth unscope/rescope
        let mut anim = ViewmodelAnimState::default();
        let shot = wpn
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .expect("scoped awp fires");
        assert!(shot.was_scoped);
        anim.on_shot_fired(WeaponId::Awp);
        assert_eq!(wpn.zoom_tier, 1, "initial 0.12 kick stays scoped briefly");

        let mut saw_unscoped_viewmodel = false;
        let mut max_cant_rad = 0.0_f32;
        let mut max_bolt_slide = 0.0_f32;
        let mut max_handle_rot = 0.0_f32;

        // Step 0.95 s (~122 ticks): unscopes t = 0.12..0.84, auto-rescope triggers cleanly at t >= 0.84
        for tick in 0..176 {
            wpn.step_tick(TICK_DT_F32, &cfg.weapons);
            let pose = anim.step_frame(TICK_DT_F32, &wpn, 0.0, 0.0, true, None);
            if !pose.hidden && (30..=96).contains(&tick) {
                saw_unscoped_viewmodel = true;
            }
            max_cant_rad = max_cant_rad.max(pose.bolt_roll_rad.abs());
            max_bolt_slide = max_bolt_slide.max(pose.bolt_offset_z.abs());
            max_handle_rot = max_handle_rot.max(pose.bolt_handle_rot_rad.abs());
            if tick == 128 {
                assert_eq!(wpn.zoom_tier, 0, "at 1.0s (t~0.74) scope remains down during bolt rack");
                assert!(
                    wpn.try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                        .is_none(),
                    "mid-bolt shot at 1.0s must be rejected"
                );
            }
            if tick == 150 {
                assert_eq!(wpn.zoom_tier, 1, "at t >= 0.84 (~1.14s) auto-rescope must restore 2.5x zoom");
                assert!(
                    wpn.try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                        .is_none(),
                    "shot before 1.35s cycle end must still be rejected"
                );
            }
        }
        assert!(saw_unscoped_viewmodel, "AWP viewmodel must be visible during bolt rack window");
        assert!(max_cant_rad > 0.18, "AWP bolt rack must cant inward ~14 deg");
        assert!(max_bolt_slide > 0.08, "AWP bolt must slide backward");
        assert!(max_handle_rot > 0.80, "AWP bolt handle must rotate +65 deg");
        assert!(
            wpn.try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                .is_some(),
            "AWP must be ready immediately after 1.35 s cycle"
        );

        // Quick-switch during bolt cooldown: Shot AWP -> Slot 3 Karambit -> back Slot 1 AWP never deadlocks
        let mut qs = WeaponController::new(WeaponId::Awp, &cfg.weapons);
        qs.cycle_zoom(&cfg.weapons);
        assert!(qs
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .is_some());
        assert_eq!(qs.equip_slot(3, &cfg.weapons), Some(WeaponId::Karambit));
        assert_eq!(qs.zoom_tier, 0, "switching to Karambit cancels scope");
        let mut k_anim = ViewmodelAnimState::default();
        let mut saw_mid_spin = false;
        for _ in 0..72 {
            qs.step_tick(TICK_DT_F32, &cfg.weapons);
            let k_pose = k_anim.step_frame(TICK_DT_F32, &qs, 0.0, 0.0, true, None);
            if k_pose.karambit_pullout_t > 0.20 && k_pose.karambit_pullout_t < 0.80 {
                saw_mid_spin = true;
            }
        }
        assert!(saw_mid_spin);
        let k_done = k_anim.step_frame(TICK_DT_F32, &qs, 0.0, 0.0, true, None);
        assert!((k_done.karambit_pullout_t - 1.0).abs() < 1e-4);
        assert!(qs.try_slash(true, &cfg.weapons));

        // Finish remainder of AWP cooldown, quick-switch back to Slot 1 AWP, finish 0.55s equip
        for _ in 0..110 {
            qs.step_tick(TICK_DT_F32, &cfg.weapons);
        }
        assert_eq!(qs.quick_switch(&cfg.weapons), Some(WeaponId::Awp));
        for _ in 0..75 {
            qs.step_tick(TICK_DT_F32, &cfg.weapons);
        }
        assert!(
            qs.try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                .is_some(),
            "quick-switched AWP must never deadlock cooldown"
        );

        // Scout: single 2.5x zoom + fast 0.75 s cycle
        let mut scout = WeaponController::new(WeaponId::Scout, &cfg.weapons);
        assert_eq!(WeaponId::Scout.max_zoom_tiers(), 2);
        scout.cycle_zoom(&cfg.weapons);
        assert_eq!(scout.zoom_tier, 1);
        assert!(scout
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .is_some());
        for _ in 0..98 {
            scout.step_tick(TICK_DT_F32, &cfg.weapons);
        }
        assert!(scout
            .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
            .is_some());
    }

    #[test]
    fn movement_error_bands_and_spread_cone_match_valorant_spec() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let basis = (Vec3::NEG_Z, Vec3::X, Vec3::Y);
        let mut player = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let rifle = WeaponController::new(WeaponId::Rifle, &cfg.weapons);
        let v_max = player.max_run_speed(&cfg.movement, rifle.run_speed_multiplier(&cfg.weapons));

        player.vel.x = v_max * 0.27;
        assert_eq!(
            rifle.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons),
            0.0
        );
        player.vel.x = v_max * 0.28;
        assert!(rifle.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) > 0.0);
        player.vel.x = v_max * cfg.movement.walk_speed_ratio_of_run.as_f32();
        assert!(
            (rifle.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) - 3.0).abs()
                < 1e-4
        );
        player.crouched = true;
        player.vel.x = v_max * cfg.movement.crouch_speed_ratio_of_run.as_f32();
        assert!(
            (rifle.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) - 0.80).abs()
                < 1e-4
        );
        player.crouched = false;
        player.vel.x = v_max;
        assert!(
            (rifle.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) - 6.0).abs()
                < 1e-4
        );
        player.grounded = false;
        assert!(
            (rifle.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) - 10.0).abs()
                < 1e-4
        );

        // Exact movement speeds across Rifle / AWP / Scout / Karambit
        let mut rifle_ads = WeaponController::new(WeaponId::Rifle, &cfg.weapons);
        rifle_ads.cycle_zoom(&cfg.weapons);
        let rifle_ads_max =
            player.max_run_speed(&cfg.movement, rifle_ads.run_speed_multiplier(&cfg.weapons));
        assert!((v_max - 5.400).abs() <= 0.005);
        assert!((rifle_ads_max - 4.100).abs() <= 0.005);

        player.grounded = true;
        let mut scout = WeaponController::new(WeaponId::Scout, &cfg.weapons);
        let scout_max =
            player.max_run_speed(&cfg.movement, scout.run_speed_multiplier(&cfg.weapons));
        assert!((scout_max - 5.800).abs() <= 0.005);
        scout.cycle_zoom(&cfg.weapons);
        let scout_scoped_max =
            player.max_run_speed(&cfg.movement, scout.run_speed_multiplier(&cfg.weapons));
        assert!((scout_scoped_max - 4.900).abs() <= 0.005);

        // AWP tighter 15% deadzone & scoped ~3.69 m/s speed
        let mut awp = WeaponController::new(WeaponId::Awp, &cfg.weapons);
        let awp_max = player.max_run_speed(&cfg.movement, awp.run_speed_multiplier(&cfg.weapons));
        assert!((awp_max - 5.130).abs() <= 0.005);
        awp.cycle_zoom(&cfg.weapons);
        let awp_scoped_max =
            player.max_run_speed(&cfg.movement, awp.run_speed_multiplier(&cfg.weapons));
        assert!((awp_scoped_max - 3.690).abs() <= 0.005);
        player.vel.x = awp_max * 0.145;
        assert_eq!(
            awp.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons),
            0.0
        );
        player.vel.x = awp_max * 0.16;
        assert!(awp.current_movement_error_deg(&player, &cfg.movement, &cfg.weapons) >= 7.5);

        // 500 running Rifle shots at a 20m head target (r = 0.168m) deviate realistically (not laser)
        let mut run_wpn = WeaponController::new(WeaponId::Rifle, &cfg.weapons);
        player.vel.x = v_max;
        let head_center = Vec3::new(0.0, 1.66, -20.0);
        let eye = Vec3::new(0.0, 1.66, 0.0);
        let mut run_hits = 0_u32;
        for _ in 0..500 {
            run_wpn.fire_cooldown_sec = 0.0;
            run_wpn.firing_error_deg = 0.0;
            let s = run_wpn
                .try_fire(true, true, &player, basis, &cfg.movement, &cfg.weapons)
                .expect("fires");
            if crate::sim::hitbox::intersect_ray_sphere(eye, s.ray_dir, head_center, 0.168, 50.0)
                .is_some()
            {
                run_hits += 1;
            }
        }
        assert!(
            run_hits < 65,
            "500 full-run Rifle shots at 20m head should mostly miss due to +6.0 deg cone, got {run_hits} hits"
        );
    }
}
