use glam::{Vec2, Vec3};

use crate::config::GameConfig;
use crate::input::ActionInputState;
use crate::sim::bot_ai::{
    BotAgent, BotMovementMode, BotRenderSnapshot, BotTickContext, MAX_BOTS, RankTierBand,
};
use crate::sim::hitbox::{Aabb, AgentHitboxSpec, BotPoseQuery, HitZone, intersect_ray_sphere};
use crate::sim::movement::{MovementPolicy, MovementWorld, PlayerMovementState};
use crate::sim::tick::TICK_DT_F32;
use crate::sim::weapons::{ArmorRule, FastRng, ShootingErrorSample, WeaponController, WeaponId};
use crate::sim::{ArenaWorld, WorldBlock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AngleHoldPreset {
    CloseAngle12m,
    MidAngle18m,
    DeepAngle25m,
    LongAngle30m,
}

impl AngleHoldPreset {
    pub const ALL: [Self; 4] = [
        Self::CloseAngle12m,
        Self::MidAngle18m,
        Self::DeepAngle25m,
        Self::LongAngle30m,
    ];

    #[must_use]
    pub const fn distance_m(self) -> f32 {
        match self {
            Self::CloseAngle12m => 12.0,
            Self::MidAngle18m => 18.0,
            Self::DeepAngle25m => 25.0,
            Self::LongAngle30m => 30.0,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CloseAngle12m => "12m (Close)",
            Self::MidAngle18m => "18m (Standard)",
            Self::DeepAngle25m => "25m (Deep)",
            Self::LongAngle30m => "30m (Long)",
        }
    }
}

/// Gridshot arena density & target radius presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GridshotVariant {
    #[default]
    Ultimate,
    Speed,
    Precision,
}

impl GridshotVariant {
    pub const ALL: [Self; 3] = [Self::Speed, Self::Ultimate, Self::Precision];

    #[must_use]
    pub const fn grid_dim(self) -> usize {
        match self {
            Self::Speed => 3,
            Self::Ultimate => 4,
            Self::Precision => 5,
        }
    }

    #[must_use]
    pub const fn sphere_radius_m(self) -> f32 {
        match self {
            Self::Speed => 0.52,
            Self::Ultimate => 0.42,
            Self::Precision => 0.24,
        }
    }

    #[must_use]
    pub const fn cell_spacing_m(self) -> f32 {
        match self {
            Self::Speed => 1.32,
            Self::Ultimate => 1.15,
            Self::Precision => 0.90,
        }
    }

    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Speed => "Speed 3x3",
            Self::Ultimate => "Ultimate 4x4",
            Self::Precision => "Precision 5x5",
        }
    }
}

/// All 6 training modes including Aimlabs-style Gridshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrillKind {
    AngleHold(AngleHoldPreset),
    AngleClear,
    DeadzoneStrafe,
    MicroAdjust,
    Gridshot(GridshotVariant),
    FreeRange,
}

impl DrillKind {
    pub const ALL: [Self; 6] = [
        Self::AngleHold(AngleHoldPreset::MidAngle18m),
        Self::AngleClear,
        Self::DeadzoneStrafe,
        Self::MicroAdjust,
        Self::Gridshot(GridshotVariant::Ultimate),
        Self::FreeRange,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AngleHold(AngleHoldPreset::CloseAngle12m) => "Angle Hold (12m)",
            Self::AngleHold(AngleHoldPreset::MidAngle18m) => "Angle Hold (18m)",
            Self::AngleHold(AngleHoldPreset::DeepAngle25m) => "Angle Hold (25m)",
            Self::AngleHold(AngleHoldPreset::LongAngle30m) => "Angle Hold (30m)",
            Self::AngleClear => "Angle Clear (Slice Pie)",
            Self::DeadzoneStrafe => "Deadzone Counter-Strafe",
            Self::MicroAdjust => "Micro-Adjust Corridor",
            Self::Gridshot(GridshotVariant::Speed) => "Gridshot (Speed 3x3)",
            Self::Gridshot(GridshotVariant::Ultimate) => "Gridshot (Ultimate 4x4)",
            Self::Gridshot(GridshotVariant::Precision) => "Gridshot (Precision 5x5)",
            Self::FreeRange => "Open Practice Range",
        }
    }

    #[must_use]
    pub const fn key_id(self) -> &'static str {
        match self {
            Self::AngleHold(_) => "angle_hold",
            Self::AngleClear => "angle_clear",
            Self::DeadzoneStrafe => "deadzone_strafe",
            Self::MicroAdjust => "micro_adjust",
            Self::Gridshot(_) => "gridshot",
            Self::FreeRange => "free_range",
        }
    }

    #[must_use]
    pub const fn default_bot_movement_mode(self) -> BotMovementMode {
        match self {
            Self::AngleHold(_) => BotMovementMode::HumanizedPeeks,
            Self::AngleClear
            | Self::DeadzoneStrafe
            | Self::MicroAdjust
            | Self::Gridshot(_)
            | Self::FreeRange => BotMovementMode::Static,
        }
    }

    #[must_use]
    pub const fn default_goal(self) -> DrillGoal {
        match self {
            Self::Gridshot(_) => DrillGoal::Timed(60),
            _ => DrillGoal::BotQuota(50),
        }
    }

    #[must_use]
    pub const fn default_movement_policy(self, allow_free_move_hold: bool) -> MovementPolicy {
        match self {
            Self::AngleHold(_) => {
                if allow_free_move_hold {
                    MovementPolicy::FreeArena
                } else {
                    MovementPolicy::Locked { allow_crouch: true }
                }
            }
            Self::Gridshot(_) => MovementPolicy::Locked { allow_crouch: false },
            Self::DeadzoneStrafe => MovementPolicy::BoundedStrafe {
                min_x: -7.0,
                max_x: 7.0,
                min_z: -1.5,
                max_z: 1.5,
            },
            Self::MicroAdjust => MovementPolicy::BoundedStrafe {
                min_x: -3.2,
                max_x: 3.2,
                min_z: -1.2,
                max_z: 1.2,
            },
            Self::AngleClear | Self::FreeRange => MovementPolicy::FreeArena,
        }
    }
}

/// Finite/endless run objective determining auto-completion and Career PB bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrillGoal {
    BotQuota(u32),
    Timed(u32),
    Endless,
}

impl DrillGoal {
    pub const ALL: [Self; 6] = [
        Self::BotQuota(30),
        Self::BotQuota(50),
        Self::BotQuota(100),
        Self::Timed(30),
        Self::Timed(60),
        Self::Endless,
    ];

    /// Compact 5-option single-line bar for the minimalist PLAY workspace.
    pub const LOBBY_GOALS: [Self; 5] = [
        Self::BotQuota(30),
        Self::BotQuota(50),
        Self::BotQuota(100),
        Self::Timed(60),
        Self::Endless,
    ];

    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::BotQuota(30) => "30 Bots",
            Self::BotQuota(50) => "50 Bots",
            Self::BotQuota(100) => "100 Bots",
            Self::BotQuota(_) => "Quota",
            Self::Timed(30) => "30s",
            Self::Timed(60) => "60s",
            Self::Timed(_) => "Timed",
            Self::Endless => "Endless",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BotQuota(30) => "30 Bots",
            Self::BotQuota(50) => "50 Bots",
            Self::BotQuota(100) => "100 Bots",
            Self::BotQuota(_) => "Bot Quota",
            Self::Timed(30) => "30s Timed",
            Self::Timed(60) => "60s Timed",
            Self::Timed(_) => "Timed Drill",
            Self::Endless => "Endless (Unranked)",
        }
    }

    #[must_use]
    pub const fn key_id(self) -> &'static str {
        match self {
            Self::BotQuota(30) => "bots_30",
            Self::BotQuota(50) => "bots_50",
            Self::BotQuota(100) => "bots_100",
            Self::BotQuota(_) => "bots_custom",
            Self::Timed(30) => "timed_30",
            Self::Timed(60) => "timed_60",
            Self::Timed(_) => "timed_custom",
            Self::Endless => "endless",
        }
    }

    #[must_use]
    pub const fn is_ranked(self) -> bool {
        !matches!(self, Self::Endless)
    }

    #[must_use]
    pub const fn duration_sec(self) -> f32 {
        match self {
            Self::Timed(secs) => secs as f32,
            Self::BotQuota(_) | Self::Endless => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarmupPlaylistPreset {
    CompetitiveWarmup,
    PeekDefenseFocus,
    RadiantGauntlet,
}

impl WarmupPlaylistPreset {
    pub const ALL: [Self; 3] = [
        Self::CompetitiveWarmup,
        Self::PeekDefenseFocus,
        Self::RadiantGauntlet,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CompetitiveWarmup => "Competitive Warmup (4 Stages)",
            Self::PeekDefenseFocus => "Peek Defense Focus (3 Stages)",
            Self::RadiantGauntlet => "Radiant Mechanics Gauntlet (4 Stages)",
        }
    }

    #[must_use]
    pub fn stages(self) -> &'static [(DrillKind, f32)] {
        match self {
            Self::CompetitiveWarmup => &[
                (DrillKind::MicroAdjust, 45.0),
                (DrillKind::DeadzoneStrafe, 45.0),
                (DrillKind::AngleClear, 45.0),
                (DrillKind::AngleHold(AngleHoldPreset::MidAngle18m), 45.0),
            ],
            Self::PeekDefenseFocus => &[
                (DrillKind::AngleHold(AngleHoldPreset::CloseAngle12m), 40.0),
                (DrillKind::AngleHold(AngleHoldPreset::MidAngle18m), 40.0),
                (DrillKind::AngleHold(AngleHoldPreset::LongAngle30m), 40.0),
            ],
            Self::RadiantGauntlet => &[
                (DrillKind::DeadzoneStrafe, 45.0),
                (DrillKind::MicroAdjust, 45.0),
                (DrillKind::AngleHold(AngleHoldPreset::DeepAngle25m), 45.0),
                (DrillKind::AngleClear, 45.0),
            ],
        }
    }
}

/// Tag describing the live scoring outcome of an individual shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScoreEventKind {
    #[default]
    None,
    Kill,
    KillDeadzone,
    KillHeadshot,
    MissDeadzone,
    MissMoving,
}

/// Zero-allocation Aimlabs-style live scoring accumulator tracking kills, streaks, and miss penalties.
#[derive(Debug, Clone, Copy, Default)]
pub struct LiveScoreState {
    pub raw_score: f64,
    pub display_score: i32,
    pub streak: u32,
    pub best_streak: u32,
    pub last_delta: i32,
    pub last_kind: ScoreEventKind,
}

impl LiveScoreState {
    pub fn on_kill(
        &mut self,
        headshot: bool,
        clean_deadzone: bool,
        ttk_ms: Option<f32>,
        shots_hit: u32,
        shots_fired: u32,
    ) -> i32 {
        self.streak = self.streak.saturating_add(1);
        self.best_streak = self.best_streak.max(self.streak);
        let base_kill = 1000.0_f32;
        let hs_bonus = if headshot { 500.0 } else { 0.0 };
        let dz_bonus = if clean_deadzone { 300.0 } else { 0.0 };
        let ttk_bonus = ttk_ms.map_or(0.0, |ms| ((800.0 - ms) * 1.25).clamp(0.0, 600.0));
        let streak_mult = 1.0 + (self.streak.min(10) as f32) * 0.05;
        let kill_pts = ((base_kill + hs_bonus + dz_bonus + ttk_bonus) * streak_mult).round() as i32;
        self.raw_score += f64::from(kill_pts);
        self.refresh_display_score(shots_hit, shots_fired);
        self.last_delta = kill_pts;
        self.last_kind = if headshot {
            ScoreEventKind::KillHeadshot
        } else if clean_deadzone {
            ScoreEventKind::KillDeadzone
        } else {
            ScoreEventKind::Kill
        };
        kill_pts
    }

    pub fn on_gridshot_hit(
        &mut self,
        ttk_ms: Option<f32>,
        shots_hit: u32,
        shots_fired: u32,
    ) -> i32 {
        self.streak = self.streak.saturating_add(1);
        self.best_streak = self.best_streak.max(self.streak);
        let base_hit = 220.0_f32;
        let speed_bonus = ttk_ms.map_or(0.0, |ms| ((550.0 - ms) * 0.30).clamp(0.0, 120.0));
        let streak_mult = 1.0 + (self.streak.min(15) as f32) * 0.025;
        let pts = ((base_hit + speed_bonus) * streak_mult).round() as i32;
        self.raw_score += f64::from(pts);
        self.refresh_display_score(shots_hit, shots_fired);
        self.last_delta = pts;
        self.last_kind = ScoreEventKind::KillHeadshot;
        pts
    }

    pub fn on_miss(&mut self, in_deadzone: bool, shots_hit: u32, shots_fired: u32) -> i32 {
        self.streak = 0;
        let miss_penalty = if in_deadzone { 150 } else { 250 };
        self.raw_score = (self.raw_score - f64::from(miss_penalty)).max(0.0);
        self.refresh_display_score(shots_hit, shots_fired);
        self.last_delta = -miss_penalty;
        self.last_kind = if in_deadzone {
            ScoreEventKind::MissDeadzone
        } else {
            ScoreEventKind::MissMoving
        };
        -miss_penalty
    }

    pub fn refresh_display_score(&mut self, shots_hit: u32, shots_fired: u32) -> i32 {
        if shots_fired == 0 {
            self.display_score = 0;
            return 0;
        }
        let acc = (shots_hit as f32 / shots_fired as f32).clamp(0.0, 1.0);
        self.display_score = (self.raw_score as f32 * (0.5 + 0.5 * acc)).round().max(0.0) as i32;
        self.display_score
    }
}

/// Summary outcome produced when a single tick detects a hit or kill (zero heap allocations).
#[derive(Debug, Clone, Copy)]
pub struct TickCombatEvent {
    pub shot_fired: bool,
    pub melee_slash: bool,
    pub weapon: WeaponId,
    pub hit: bool,
    pub headshot: bool,
    pub kill: bool,
    pub bot_index: u16,
    pub player_tagged: bool,
    pub distance_m: f32,
    pub hit_uv: [f32; 2],
    pub shot_dir: Vec3,
    pub impact_point: Vec3,
    pub movement_error_deg: f32,
    pub firing_error_deg: f32,
    pub total_spread_deg: f32,
    pub base_spread_deg: f32,
    pub in_deadzone: bool,
    pub player_speed_ratio: f32,
    pub ttk_ms: Option<f32>,
    pub score_delta: i32,
    pub score_event: ScoreEventKind,
}

/// Aggregate session counters for live HUD and Milestone 4 analytics/SQLite export.
#[derive(Debug, Clone, Copy, Default)]
pub struct DrillMetrics {
    pub elapsed_sec: f32,
    pub duration_sec: f32,
    pub shots_fired: u32,
    pub shots_hit: u32,
    pub headshots: u32,
    pub first_bullet_shots: u32,
    pub first_bullet_hits: u32,
    pub deadzone_shots: u32,
    pub moving_shots: u32,
    pub kills: u32,
    pub streak: u32,
    pub best_streak: u32,
    pub raw_score: f64,
    pub score: i32,
    pub strafe_reversals: u32,
    pub deadzone_penalties: u32,
    pub sum_ttk_ms: f32,
    pub ttk_samples: u32,
}

impl DrillMetrics {
    #[must_use]
    pub fn adjusted_score(&self) -> i32 {
        if self.shots_fired == 0 {
            return 0;
        }
        let acc = (self.shots_hit as f32 / self.shots_fired as f32).clamp(0.0, 1.0);
        (self.raw_score as f32 * (0.5 + 0.5 * acc)).round().max(0.0) as i32
    }

    #[must_use]
    pub fn accuracy_pct(&self) -> f32 {
        if self.shots_fired == 0 {
            0.0
        } else {
            (self.shots_hit as f32 / self.shots_fired as f32) * 100.0
        }
    }

    #[must_use]
    pub fn headshot_pct(&self) -> f32 {
        if self.shots_hit == 0 {
            0.0
        } else {
            (self.headshots as f32 / self.shots_hit as f32) * 100.0
        }
    }

    #[must_use]
    pub fn first_bullet_hs_pct(&self) -> f32 {
        if self.first_bullet_shots == 0 {
            0.0
        } else {
            (self.first_bullet_hits as f32 / self.first_bullet_shots as f32) * 100.0
        }
    }

    #[must_use]
    pub fn deadzone_discipline_pct(&self) -> f32 {
        if self.shots_fired == 0 {
            100.0
        } else {
            (self.deadzone_shots as f32 / self.shots_fired as f32) * 100.0
        }
    }

    #[must_use]
    pub fn mean_ttk_ms(&self) -> f32 {
        if self.ttk_samples == 0 {
            0.0
        } else {
            self.sum_ttk_ms / self.ttk_samples as f32
        }
    }
}

/// Active sphere target in Aimlabs-style Gridshot (fixed 3-slot pool, zero allocations).
#[derive(Debug, Clone, Copy, Default)]
pub struct GridshotTarget {
    pub active: bool,
    pub cell_idx: usize,
    pub pos: Vec3,
    pub radius: f32,
    pub spawn_tick: u64,
}

/// 60 ms expanding pop flash emitted when a Gridshot sphere is destroyed (zero allocations).
#[derive(Debug, Clone, Copy, Default)]
pub struct GridshotPopFlash {
    pub active: bool,
    pub pos: Vec3,
    pub radius: f32,
    pub timer_sec: f32,
}

pub const GRIDSHOT_FLASH_CAP: usize = 8;

/// Complete fixed-pool drill simulation engine (zero heap allocations inside `step_tick`).
#[derive(Debug, Clone)]
pub struct DrillSession {
    pub kind: DrillKind,
    pub goal: DrillGoal,
    pub bot_movement_mode: BotMovementMode,
    pub tier: RankTierBand,
    pub armor_rule: ArmorRule,
    pub peeker_latency_ms: u32,
    pub jiggle_scale: f32,
    pub counter_boost: f32,
    pub endless: bool,
    pub allow_free_move_hold: bool,
    pub movement_policy: MovementPolicy,

    pub arena: ArenaWorld,
    pub hitbox: AgentHitboxSpec,
    pub player: PlayerMovementState,
    pub weapon: WeaponController,
    pub bots: [BotAgent; MAX_BOTS],
    pub gridshot_targets: [GridshotTarget; 3],
    pub gridshot_flashes: [GridshotPopFlash; GRIDSHOT_FLASH_CAP],
    pub gridshot_flash_cursor: usize,
    pub gridshot_last_pop_tick: u64,
    pub tick_index: u64,
    pub metrics: DrillMetrics,

    pub strafe_enforce_timer_sec: f32,
    pub strafe_last_sign: i8,
    pub deadzone_warning_timer_sec: f32,
    pub rng: FastRng,
}

impl DrillSession {
    #[must_use]
    pub fn new(
        kind: DrillKind,
        tier: RankTierBand,
        weapon_id: WeaponId,
        armor_rule: ArmorRule,
        peeker_latency_ms: u32,
        duration_sec: f32,
        cfg: &GameConfig,
    ) -> Self {
        let arena = build_arena_for_drill(kind);
        let hitbox = AgentHitboxSpec::from_config(&cfg.agent);
        let player = PlayerMovementState::new(arena.player_spawn, &cfg.agent);
        let weapon = WeaponController::new(weapon_id, &cfg.weapons);
        let bots = std::array::from_fn(|i| BotAgent::inactive((i as u64 + 1) * 7919));

        let mut session = Self {
            kind,
            goal: if duration_sec > 0.0 {
                DrillGoal::Timed(duration_sec.round().max(1.0) as u32)
            } else {
                DrillGoal::BotQuota(50)
            },
            bot_movement_mode: kind.default_bot_movement_mode(),
            tier,
            armor_rule,
            peeker_latency_ms,
            jiggle_scale: 1.0,
            counter_boost: 0.0,
            endless: false,
            allow_free_move_hold: false,
            movement_policy: kind.default_movement_policy(false),
            arena,
            hitbox,
            player,
            weapon,
            bots,
            gridshot_targets: [GridshotTarget::default(); 3],
            gridshot_flashes: [GridshotPopFlash::default(); GRIDSHOT_FLASH_CAP],
            gridshot_flash_cursor: 0,
            gridshot_last_pop_tick: 0,
            tick_index: 0,
            metrics: DrillMetrics {
                duration_sec,
                ..Default::default()
            },
            strafe_enforce_timer_sec: 0.0,
            strafe_last_sign: 0,
            deadzone_warning_timer_sec: 0.0,
            rng: FastRng::new(0xD211_5E55_1001),
        };
        session.populate_drill_bots();
        session
    }

    pub fn reset_drill(&mut self, kind: DrillKind, duration_sec: f32) {
        let goal = if self.endless {
            DrillGoal::Endless
        } else {
            DrillGoal::Timed(duration_sec.round().max(1.0) as u32)
        };
        let mode = kind.default_bot_movement_mode();
        self.reset_drill_configured(kind, goal, mode, duration_sec);
    }

    pub fn reset_drill_configured(
        &mut self,
        kind: DrillKind,
        goal: DrillGoal,
        bot_mode: BotMovementMode,
        duration_sec_override: f32,
    ) {
        self.kind = kind;
        self.goal = goal;
        self.bot_movement_mode = bot_mode;
        self.endless = matches!(goal, DrillGoal::Endless);
        self.movement_policy = kind.default_movement_policy(self.allow_free_move_hold);
        self.arena = build_arena_for_drill(kind);
        self.player.reset_at(self.arena.player_spawn);
        self.weapon.error_ring.clear();
        self.weapon.firing_error_deg = 0.0;
        self.weapon.recoil_pitch_deg = 0.0;
        self.weapon.recoil_yaw_deg = 0.0;
        self.weapon.bolt_cycle_sec = 0.0;
        self.weapon.unscope_timer_sec = 0.0;
        self.weapon.pending_rescope_tier = None;
        self.tick_index = 0;
        let eff_dur = match goal {
            DrillGoal::Timed(_) if duration_sec_override > 0.0 => duration_sec_override,
            DrillGoal::Timed(secs) => secs as f32,
            DrillGoal::BotQuota(_) | DrillGoal::Endless => 0.0,
        };
        self.metrics = DrillMetrics {
            duration_sec: eff_dur,
            ..Default::default()
        };
        self.strafe_enforce_timer_sec = 0.0;
        self.strafe_last_sign = 0;
        self.deadzone_warning_timer_sec = 0.0;
        self.gridshot_targets = [GridshotTarget::default(); 3];
        self.gridshot_flashes = [GridshotPopFlash::default(); GRIDSHOT_FLASH_CAP];
        self.gridshot_flash_cursor = 0;
        self.gridshot_last_pop_tick = 0;
        self.apply_bot_movement_mode(bot_mode);
    }

    fn gridshot_cell_world_pos(variant: GridshotVariant, cell_idx: usize) -> Vec3 {
        let dim = variant.grid_dim();
        let col = cell_idx % dim;
        let row = cell_idx / dim;
        let half = (dim as f32 - 1.0) * 0.5;
        let spacing = variant.cell_spacing_m();
        let x = (col as f32 - half) * spacing;
        let y = 1.64 + (half - row as f32) * spacing * 0.85;
        Vec3::new(x, y, -10.0)
    }

    fn respawn_gridshot_slot(&mut self, slot: usize, variant: GridshotVariant, forbidden_cell: Option<usize>) {
        let total = variant.grid_dim() * variant.grid_dim();
        let mut candidates = [0_usize; 25];
        let mut count = 0_usize;
        for c in 0..total {
            if Some(c) == forbidden_cell {
                continue;
            }
            let occupied = self
                .gridshot_targets
                .iter()
                .enumerate()
                .any(|(i, t)| i != slot && t.active && t.cell_idx == c);
            if !occupied {
                candidates[count] = c;
                count += 1;
            }
        }
        let chosen = if count > 0 {
            candidates[(self.rng.next_u64() as usize) % count]
        } else {
            0
        };
        self.gridshot_targets[slot] = GridshotTarget {
            active: true,
            cell_idx: chosen,
            pos: Self::gridshot_cell_world_pos(variant, chosen),
            radius: variant.sphere_radius_m(),
            spawn_tick: self.tick_index,
        };
    }

    /// Re-populates active drill bots cleanly under a new `BotMovementMode` (hot-toggleable via UI/`F3`).
    pub fn apply_bot_movement_mode(&mut self, mode: BotMovementMode) {
        self.bot_movement_mode = mode;
        for bot in &mut self.bots {
            *bot = BotAgent::inactive(bot.rng.next_u64().max(1));
        }
        self.populate_drill_bots();
    }

    fn populate_drill_bots(&mut self) {
        let hp = self.armor_rule.max_hp();
        let mode = self.bot_movement_mode;
        match self.kind {
            DrillKind::AngleHold(preset) => {
                let z = -preset.distance_m();
                match mode {
                    BotMovementMode::HumanizedPeeks => {
                        self.bots[0].spawn_peeker(
                            Vec3::new(-3.2, 0.0, z),
                            Vec3::X,
                            2.1,
                            hp,
                            0.35,
                            Some(1),
                        );
                        self.bots[1].spawn_peeker(
                            Vec3::new(3.4, 0.0, z - 2.0),
                            Vec3::NEG_X,
                            2.1,
                            hp,
                            0.95,
                            Some(0),
                        );
                    }
                    BotMovementMode::Static => {
                        self.bots[0].spawn_static_holder(Vec3::new(-1.1, 0.0, z), false, hp);
                        self.bots[1].spawn_static_holder(Vec3::new(1.3, 0.0, z - 2.0), false, hp);
                    }
                    BotMovementMode::Strafe => {
                        self.bots[0].spawn_strafer(Vec3::new(-0.9, 0.0, z), Vec3::X, 1.4, hp);
                        self.bots[1].spawn_strafer(Vec3::new(1.1, 0.0, z - 2.0), Vec3::X, 1.4, hp);
                    }
                }
            }
            DrillKind::AngleClear => match mode {
                BotMovementMode::Static => {
                    self.bots[0].spawn_static_holder(Vec3::new(-3.6, 0.0, -10.0), false, hp);
                    self.bots[1].spawn_static_holder(Vec3::new(2.9, 0.0, -15.5), true, hp);
                    self.bots[2].spawn_static_holder(Vec3::new(-0.8, 0.65, -21.0), false, hp);
                    self.bots[3].spawn_static_holder(Vec3::new(4.2, 0.0, -27.5), false, hp);
                    self.bots[4].spawn_static_holder(Vec3::new(-4.5, 0.0, -32.0), false, hp);
                }
                BotMovementMode::Strafe => {
                    self.bots[0].spawn_strafer(Vec3::new(-3.0, 0.0, -10.0), Vec3::X, 1.1, hp);
                    self.bots[1].spawn_strafer(Vec3::new(2.5, 0.0, -15.5), Vec3::X, 1.1, hp);
                    self.bots[2].spawn_strafer(Vec3::new(3.4, 0.0, -27.5), Vec3::X, 1.2, hp);
                    self.bots[3].spawn_strafer(Vec3::new(-3.6, 0.0, -32.0), Vec3::X, 1.2, hp);
                }
                BotMovementMode::HumanizedPeeks => {
                    self.bots[0].spawn_peeker(Vec3::new(-3.6, 0.0, -10.0), Vec3::X, 1.8, hp, 0.25, None);
                    self.bots[1].spawn_peeker(Vec3::new(2.9, 0.0, -15.5), Vec3::NEG_X, 1.8, hp, 0.55, None);
                    self.bots[2].spawn_peeker(Vec3::new(-4.2, 0.0, -32.0), Vec3::X, 2.0, hp, 0.45, None);
                }
            },
            DrillKind::DeadzoneStrafe => match mode {
                BotMovementMode::Static => {
                    self.bots[0].spawn_static_holder(Vec3::new(0.0, 0.0, -18.0), false, hp);
                }
                BotMovementMode::Strafe => {
                    self.bots[0].spawn_strafer(Vec3::new(0.0, 0.0, -18.0), Vec3::X, 2.6, hp);
                }
                BotMovementMode::HumanizedPeeks => {
                    self.bots[0].spawn_peeker(Vec3::new(-2.2, 0.0, -18.0), Vec3::X, 2.2, hp, 0.25, None);
                }
            },
            DrillKind::MicroAdjust => match mode {
                BotMovementMode::Static => {
                    self.bots[0].spawn_static_holder(Vec3::new(-1.3, 0.0, -22.0), false, hp);
                    self.bots[1].spawn_static_holder(Vec3::new(0.8, 0.0, -22.0), false, hp);
                    self.bots[2].spawn_static_holder(Vec3::new(2.1, 0.0, -24.0), false, hp);
                }
                BotMovementMode::Strafe => {
                    self.bots[0].spawn_strafer(Vec3::new(-1.5, 0.0, -22.0), Vec3::X, 0.85, hp);
                    self.bots[1].spawn_strafer(Vec3::new(0.7, 0.0, -22.0), Vec3::X, 0.85, hp);
                    self.bots[2].spawn_strafer(Vec3::new(2.2, 0.0, -24.0), Vec3::X, 0.85, hp);
                }
                BotMovementMode::HumanizedPeeks => {
                    self.bots[0].spawn_peeker(Vec3::new(-2.6, 0.0, -22.0), Vec3::X, 1.8, hp, 0.2, Some(1));
                    self.bots[1].spawn_peeker(Vec3::new(2.6, 0.0, -24.0), Vec3::NEG_X, 1.8, hp, 0.6, Some(0));
                }
            },
            DrillKind::Gridshot(variant) => {
                for slot in 0..3 {
                    self.respawn_gridshot_slot(slot, variant, None);
                }
            }
            DrillKind::FreeRange => match mode {
                BotMovementMode::Static => {
                    self.bots[0].spawn_static_holder(Vec3::new(-4.5, 0.0, -10.0), false, hp);
                    self.bots[1].spawn_static_holder(Vec3::new(-0.8, 0.0, -20.0), false, hp);
                    self.bots[2].spawn_static_holder(Vec3::new(4.2, 0.0, -20.0), true, hp);
                    self.bots[3].spawn_static_holder(Vec3::new(1.5, 0.0, -30.0), false, hp);
                }
                BotMovementMode::Strafe => {
                    self.bots[0].spawn_strafer(Vec3::new(-2.8, 0.0, -12.0), Vec3::X, 1.6, hp);
                    self.bots[1].spawn_strafer(Vec3::new(0.8, 0.0, -20.0), Vec3::X, 2.2, hp);
                    self.bots[2].spawn_strafer(Vec3::new(2.0, 0.0, -30.0), Vec3::X, 2.2, hp);
                }
                BotMovementMode::HumanizedPeeks => {
                    self.bots[0].spawn_static_holder(Vec3::new(-4.5, 0.0, -10.0), false, hp);
                    self.bots[1].spawn_peeker(Vec3::new(-2.0, 0.0, -20.0), Vec3::X, 2.6, hp, 0.25, None);
                    self.bots[2].spawn_static_holder(Vec3::new(4.2, 0.0, -20.0), true, hp);
                    self.bots[3].spawn_peeker(Vec3::new(2.0, 0.0, -30.0), Vec3::NEG_X, 2.8, hp, 0.65, None);
                }
            },
        }
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        if self.endless {
            return false;
        }
        match self.goal {
            DrillGoal::BotQuota(quota) => self.metrics.kills >= quota,
            DrillGoal::Timed(secs) => {
                let target = if self.metrics.duration_sec > 0.0 {
                    self.metrics.duration_sec
                } else {
                    secs as f32
                };
                target > 0.0 && self.metrics.elapsed_sec >= target
            }
            DrillGoal::Endless => false,
        }
    }

    /// Returns delayed render snapshots (`0..=120 ms` Peeker's Advantage buffer) for all active bots.
    #[must_use]
    pub fn bot_snapshot(&self, idx: usize) -> BotRenderSnapshot {
        self.bots[idx].delayed_snapshot(self.peeker_latency_ms)
    }

    /// Executes one deterministic 128 Hz simulation tick with ZERO heap allocations.
    pub fn step_tick(
        &mut self,
        input: ActionInputState,
        yaw_deg: f64,
        basis: (Vec3, Vec3, Vec3),
        cfg: &GameConfig,
    ) -> TickCombatEvent {
        self.tick_index = self.tick_index.saturating_add(1);
        self.metrics.elapsed_sec += TICK_DT_F32;
        self.deadzone_warning_timer_sec = (self.deadzone_warning_timer_sec - TICK_DT_F32).max(0.0);

        if input.quick_switch_pressed {
            self.weapon.quick_switch(&cfg.weapons);
        } else if let Some(slot) = input.slot_request {
            self.weapon.equip_slot(slot, &cfg.weapons);
        }
        if self.weapon.hold_to_scope {
            self.weapon.apply_hold_zoom(input.ads_held, &cfg.weapons);
        } else if input.ads_just_pressed {
            self.weapon.cycle_zoom(&cfg.weapons);
        }
        if input.reload_pressed {
            self.weapon.start_reload(&cfg.weapons);
        }

        let speed_mult = self.weapon.run_speed_multiplier(&cfg.weapons);
        self.player.step_tick(
            TICK_DT_F32,
            input,
            yaw_deg,
            speed_mult,
            &cfg.movement,
            MovementWorld {
                colliders: &self.arena.colliders,
                bounds: self.arena.player_bounds,
                policy: self.movement_policy,
            },
        );
        self.weapon.step_tick(TICK_DT_F32, &cfg.weapons);

        // Track A/D strafe discipline for DeadzoneStrafe drill
        if self.kind == DrillKind::DeadzoneStrafe {
            let dir_sign = if input.move_right && !input.move_left {
                1
            } else if input.move_left && !input.move_right {
                -1
            } else {
                0
            };
            if dir_sign != 0 && dir_sign != self.strafe_last_sign {
                self.strafe_last_sign = dir_sign;
                self.strafe_enforce_timer_sec = 0.0;
                self.metrics.strafe_reversals = self.metrics.strafe_reversals.saturating_add(1);
            } else {
                self.strafe_enforce_timer_sec += TICK_DT_F32;
            }
        }

        let player_vel_xz = Vec2::new(self.player.vel.x, self.player.vel.z);
        let hip_mult = self.weapon.hipfire_run_speed_multiplier(&cfg.weapons);
        let max_run_now = self.player.max_run_speed(&cfg.movement, hip_mult);
        let speed_ratio_now = (self.player.horizontal_speed() / max_run_now.max(0.01)).clamp(0.0, 2.0);
        let in_deadzone = self
            .weapon
            .is_player_in_deadzone(&self.player, &cfg.movement, &cfg.weapons);
        let max_hp = self.armor_rule.max_hp();
        let mut player_tagged = false;
        let mut pending_trade: Option<(usize, f32)> = None;

        let ctx = BotTickContext {
            dt: TICK_DT_F32,
            tick_index: self.tick_index,
            tier: self.tier,
            jiggle_scale: self.jiggle_scale,
            counter_boost: self.counter_boost,
            player_pos: self.player.pos,
            player_vel_xz,
            player_in_deadzone: in_deadzone,
            max_hp,
        };

        for idx in 0..MAX_BOTS {
            if !self.bots[idx].active {
                continue;
            }
            if self.bots[idx].step_tick(ctx) {
                player_tagged = true;
            }
            if self.bots[idx].trade_trigger_pending {
                self.bots[idx].trade_trigger_pending = false;
                if let Some(partner) = self.bots[idx].trade_partner {
                    pending_trade = Some((partner, self.bots[idx].wide_dist_m));
                }
            }
        }
        if let Some((partner, wide_dist)) = pending_trade
            && partner < MAX_BOTS
        {
            self.bots[partner].trigger_trade_swing(wide_dist);
        }
        if player_tagged {
            self.player.apply_tag(&cfg.movement);
        }

        let mut event = TickCombatEvent {
            shot_fired: false,
            melee_slash: false,
            weapon: self.weapon.active,
            hit: false,
            headshot: false,
            kill: false,
            bot_index: 0,
            player_tagged,
            distance_m: 0.0,
            hit_uv: [0.0, 0.0],
            shot_dir: basis.0,
            impact_point: Vec3::ZERO,
            movement_error_deg: 0.0,
            firing_error_deg: 0.0,
            total_spread_deg: 0.0,
            base_spread_deg: 0.0,
            in_deadzone,
            player_speed_ratio: speed_ratio_now,
            ttk_ms: None,
            score_delta: 0,
            score_event: ScoreEventKind::None,
        };

        for f in &mut self.gridshot_flashes {
            if f.active {
                f.timer_sec -= TICK_DT_F32;
                if f.timer_sec <= 0.0 {
                    f.active = false;
                }
            }
        }

        let eye_pos = self.player.pos + Vec3::new(0.0, self.player.eye_height_m, 0.0);
        if self.weapon.active.is_melee() {
            event.melee_slash = self.weapon.try_slash(input.fire_just_pressed, &cfg.weapons);
            return event;
        }
        if let DrillKind::Gridshot(variant) = self.kind {
            // Instant 1-tap responsiveness in Gridshot (no recoil/cooldown lock on rapid clicks)
            self.weapon.fire_cooldown_sec = 0.0;
            self.weapon.firing_error_deg = 0.0;
            self.weapon.recoil_pitch_deg = 0.0;
            self.weapon.recoil_yaw_deg = 0.0;
            if let Some(shot) = self.weapon.try_fire(
                input.fire_just_pressed,
                input.fire_just_pressed,
                &self.player,
                basis,
                &cfg.movement,
                &cfg.weapons,
            ) {
                event.shot_fired = true;
                event.weapon = shot.weapon;
                event.shot_dir = basis.0;
                event.movement_error_deg = 0.0;
                event.firing_error_deg = 0.0;
                event.total_spread_deg = 0.0;
                event.base_spread_deg = 0.0;
                event.in_deadzone = true;

                self.metrics.shots_fired = self.metrics.shots_fired.saturating_add(1);
                self.metrics.first_bullet_shots = self.metrics.first_bullet_shots.saturating_add(1);
                self.metrics.deadzone_shots = self.metrics.deadzone_shots.saturating_add(1);

                let mut best_hit: Option<(usize, f32)> = None;
                let mut best_t = 30.0_f32;
                for (slot, target) in self.gridshot_targets.iter().enumerate() {
                    if !target.active {
                        continue;
                    }
                    if let Some(t) = intersect_ray_sphere(eye_pos, basis.0, target.pos, target.radius, best_t) {
                        best_t = t;
                        best_hit = Some((slot, t));
                    }
                }
                event.impact_point = eye_pos + basis.0 * best_t;

                let mut live = LiveScoreState {
                    raw_score: self.metrics.raw_score,
                    display_score: self.metrics.score,
                    streak: self.metrics.streak,
                    best_streak: self.metrics.best_streak,
                    last_delta: 0,
                    last_kind: ScoreEventKind::None,
                };

                if let Some((slot, dist_m)) = best_hit {
                    self.metrics.shots_hit = self.metrics.shots_hit.saturating_add(1);
                    self.metrics.headshots = self.metrics.headshots.saturating_add(1);
                    self.metrics.first_bullet_hits = self.metrics.first_bullet_hits.saturating_add(1);
                    self.metrics.kills = self.metrics.kills.saturating_add(1);

                    let ttk_ms = if self.gridshot_last_pop_tick > 0 {
                        Some(self.tick_index.saturating_sub(self.gridshot_last_pop_tick) as f32 * TICK_DT_F32 * 1000.0)
                    } else {
                        None
                    };
                    self.gridshot_last_pop_tick = self.tick_index;
                    if let Some(ms) = ttk_ms {
                        self.metrics.sum_ttk_ms += ms;
                        self.metrics.ttk_samples = self.metrics.ttk_samples.saturating_add(1);
                    }

                    let destroyed = self.gridshot_targets[slot];
                    self.gridshot_flashes[self.gridshot_flash_cursor] = GridshotPopFlash {
                        active: true,
                        pos: destroyed.pos,
                        radius: destroyed.radius,
                        timer_sec: 0.060,
                    };
                    self.gridshot_flash_cursor = (self.gridshot_flash_cursor + 1) % GRIDSHOT_FLASH_CAP;
                    self.respawn_gridshot_slot(slot, variant, Some(destroyed.cell_idx));

                    let pts = live.on_gridshot_hit(ttk_ms, self.metrics.shots_hit, self.metrics.shots_fired);
                    self.metrics.raw_score = live.raw_score;
                    self.metrics.streak = live.streak;
                    self.metrics.best_streak = live.best_streak;

                    event.hit = true;
                    event.headshot = true;
                    event.kill = true;
                    event.bot_index = (slot + 1) as u16;
                    event.distance_m = dist_m;
                    event.hit_uv = [0.0, 0.90];
                    event.ttk_ms = ttk_ms;
                    event.score_delta = pts;
                    event.score_event = live.last_kind;

                    if self.weapon.infinite_ammo {
                        self.weapon.instant_refill(&cfg.weapons);
                    }
                } else {
                    let delta = live.on_miss(true, self.metrics.shots_hit, self.metrics.shots_fired);
                    self.metrics.streak = live.streak;
                    self.metrics.raw_score = live.raw_score;
                    event.score_delta = delta;
                    event.score_event = live.last_kind;
                }
                self.metrics.score = self.metrics.adjusted_score();
                self.weapon.error_ring.push(ShootingErrorSample {
                    movement_error_deg: 0.0,
                    firing_error_deg: 0.0,
                    in_deadzone: true,
                    hit: event.hit,
                    headshot: event.headshot,
                });
            }
            return event;
        }

        if let Some(shot) = self.weapon.try_fire(
            input.fire_held,
            input.fire_just_pressed,
            &self.player,
            basis,
            &cfg.movement,
            &cfg.weapons,
        ) {
            event.shot_fired = true;
            event.weapon = shot.weapon;
            event.shot_dir = shot.ray_dir;
            event.movement_error_deg = shot.movement_error_deg;
            event.firing_error_deg = shot.firing_error_deg;
            event.total_spread_deg = shot.total_spread_deg;
            event.base_spread_deg = shot.base_spread_deg;
            event.in_deadzone = shot.in_deadzone;

            self.metrics.shots_fired = self.metrics.shots_fired.saturating_add(1);
            let is_first_bullet = self.weapon.burst_count == 1;
            if is_first_bullet {
                self.metrics.first_bullet_shots =
                    self.metrics.first_bullet_shots.saturating_add(1);
            }
            if shot.in_deadzone {
                self.metrics.deadzone_shots = self.metrics.deadzone_shots.saturating_add(1);
            } else {
                self.metrics.moving_shots = self.metrics.moving_shots.saturating_add(1);
                if self.kind == DrillKind::DeadzoneStrafe {
                    self.metrics.deadzone_penalties =
                        self.metrics.deadzone_penalties.saturating_add(1);
                    self.deadzone_warning_timer_sec = 0.75;
                }
            }

            let mut max_dist = 120.0_f32;
            for wall in &self.arena.colliders {
                if let Some(t_wall) = wall.intersect_ray(eye_pos, shot.ray_dir, max_dist) {
                    max_dist = max_dist.min(t_wall);
                }
            }

            let mut best_hit: Option<(usize, HitZone, f32, Vec3, [f32; 2])> = None;
            for idx in 0..MAX_BOTS {
                let snap = self.bot_snapshot(idx);
                if !snap.alive {
                    continue;
                }
                if let Some(hit) = self.hitbox.raycast_bot_pose(
                    eye_pos,
                    shot.ray_dir,
                    BotPoseQuery {
                        foot_pos: snap.pos,
                        yaw_rad: snap.yaw_rad,
                        crouch_t: snap.crouch_t,
                        stride_phase: snap.stride_phase,
                        stride_amp: snap.stride_amp,
                    },
                    max_dist,
                ) {
                    max_dist = hit.distance_m;
                    best_hit = Some((idx, hit.zone, hit.distance_m, hit.world_point, hit.silhouette_uv));
                }
            }

            event.impact_point = eye_pos + shot.ray_dir * max_dist.min(80.0);

            if let Some((bot_idx, zone, dist_m, world_pt, uv)) = best_hit {
                let dmg = WeaponController::damage_for_hit(
                    shot.weapon,
                    zone,
                    dist_m,
                    self.armor_rule,
                    &cfg.weapons,
                );
                event.hit = dmg > 0.0;
                event.headshot = zone == HitZone::Head;
                event.bot_index = (bot_idx + 1) as u16;
                event.distance_m = dist_m;
                event.hit_uv = uv;
                event.impact_point = world_pt;

                if event.hit {
                    self.metrics.shots_hit = self.metrics.shots_hit.saturating_add(1);
                    if event.headshot {
                        self.metrics.headshots = self.metrics.headshots.saturating_add(1);
                        if is_first_bullet {
                            self.metrics.first_bullet_hits =
                                self.metrics.first_bullet_hits.saturating_add(1);
                        }
                    }

                    let bot = &mut self.bots[bot_idx];
                    bot.hp = (bot.hp - dmg).max(0.0);
                    if bot.hp <= 0.0 {
                        event.kill = true;
                        let ttk_ms = bot.exposed_since_tick.map(|start_tick| {
                            self.tick_index.saturating_sub(start_tick) as f32
                                * TICK_DT_F32
                                * 1000.0
                        });
                        event.ttk_ms = ttk_ms;
                        if let Some(ms) = ttk_ms {
                            self.metrics.sum_ttk_ms += ms;
                            self.metrics.ttk_samples = self.metrics.ttk_samples.saturating_add(1);
                        }

                        self.metrics.kills = self.metrics.kills.saturating_add(1);
                        let mut live = LiveScoreState {
                            raw_score: self.metrics.raw_score,
                            display_score: self.metrics.score,
                            streak: self.metrics.streak,
                            best_streak: self.metrics.best_streak,
                            last_delta: 0,
                            last_kind: ScoreEventKind::None,
                        };
                        let pts = live.on_kill(
                            event.headshot,
                            shot.in_deadzone && shot.movement_error_deg == 0.0,
                            event.ttk_ms,
                            self.metrics.shots_hit,
                            self.metrics.shots_fired,
                        );
                        self.metrics.raw_score = live.raw_score;
                        self.metrics.streak = live.streak;
                        self.metrics.best_streak = live.best_streak;
                        event.score_delta = pts;
                        event.score_event = live.last_kind;

                        let respawn = match self.kind {
                            DrillKind::AngleClear => 2.2,
                            DrillKind::MicroAdjust | DrillKind::DeadzoneStrafe => 0.25,
                            _ => 0.85,
                        };
                        bot.kill(respawn);
                        if self.weapon.infinite_ammo {
                            self.weapon.instant_refill(&cfg.weapons);
                        }

                        // Relocate static/strafing micro-adjust or deadzone bots horizontally within tight bounds
                        if self.kind == DrillKind::MicroAdjust {
                            let new_x = self.rng.range_f32(-3.0, 3.0);
                            let new_z = self.rng.range_f32(-24.0, -18.0);
                            bot.cover_pos = Vec3::new(new_x, 0.0, new_z);
                        } else if self.kind == DrillKind::DeadzoneStrafe && self.bot_movement_mode == BotMovementMode::Static {
                            let new_x = self.rng.range_f32(-2.6, 2.6);
                            bot.cover_pos = Vec3::new(new_x, 0.0, -18.0);
                        }
                    }
                }
            }

            if !event.hit {
                let mut live = LiveScoreState {
                    raw_score: self.metrics.raw_score,
                    display_score: self.metrics.score,
                    streak: self.metrics.streak,
                    best_streak: self.metrics.best_streak,
                    last_delta: 0,
                    last_kind: ScoreEventKind::None,
                };
                let delta = live.on_miss(shot.in_deadzone, self.metrics.shots_hit, self.metrics.shots_fired);
                self.metrics.streak = live.streak;
                self.metrics.raw_score = live.raw_score;
                event.score_delta = delta;
                event.score_event = live.last_kind;
            }
            self.metrics.score = self.metrics.adjusted_score();

            let hud_firing_err = if shot.weapon == WeaponId::Awp && !shot.was_scoped {
                shot.base_spread_deg
            } else {
                shot.firing_error_deg
            };
            self.weapon.error_ring.push(ShootingErrorSample {
                movement_error_deg: shot.movement_error_deg,
                firing_error_deg: hud_firing_err,
                in_deadzone: shot.in_deadzone,
                hit: event.hit,
                headshot: event.headshot,
            });
        }

        event
    }
}

fn build_arena_for_drill(kind: DrillKind) -> ArenaWorld {
    let mut arena = ArenaWorld::build_range_arena();
    let wall_col = [0.22, 0.26, 0.31];
    let crate_col = [0.38, 0.34, 0.28];
    let metal_col = [0.18, 0.22, 0.27];

    match kind {
        DrillKind::AngleHold(preset) => {
            arena.blocks.truncate(4); // Keep perimeter walls only
            let z = -preset.distance_m();
            // Left & right 2.4m peeking cubby pillars with 1.64m head-level reference trim
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(-3.2, 1.2, z + 0.9),
                    Vec3::new(1.4, 1.2, 0.45),
                ),
                color: wall_col,
                show_head_trim: true,
            });
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(3.4, 1.2, z - 1.1),
                    Vec3::new(1.4, 1.2, 0.45),
                ),
                color: wall_col,
                show_head_trim: true,
            });
            // Clean background range wall behind peek lane carrying a continuous 1.64m trim line
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(0.0, 1.6, z - 6.5),
                    Vec3::new(9.5, 1.6, 0.45),
                ),
                color: wall_col,
                show_head_trim: true,
            });
            // Downrange 1.05m VALORANT crouch crates for elevation/scale reference (never obstructing spawn FOV)
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(0.0, 0.525, z - 3.4),
                    Vec3::new(0.70, 0.525, 0.70),
                ),
                color: crate_col,
                show_head_trim: false,
            });
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(-5.4, 0.525, z * 0.55),
                    Vec3::new(0.65, 0.525, 0.65),
                ),
                color: crate_col,
                show_head_trim: false,
            });
            arena.colliders = arena.blocks.iter().map(|b| b.bounds).collect();
        }
        DrillKind::AngleClear => {
            arena.blocks.truncate(4);
            arena.player_spawn = Vec3::new(0.0, 0.0, 2.0);
            // Multi-corner slicing-the-pie lane (left corner, right wall, center head-glitch box, back corners)
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(-2.8, 1.5, -7.2),
                    Vec3::new(1.4, 1.5, 0.55),
                ),
                color: wall_col,
                show_head_trim: true,
            });
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(2.2, 1.5, -13.0),
                    Vec3::new(1.5, 1.5, 0.55),
                ),
                color: wall_col,
                show_head_trim: true,
            });
            // Head-glitch elevation crate (0.65m height)
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(-0.8, 0.325, -21.0),
                    Vec3::new(0.9, 0.325, 0.9),
                ),
                color: crate_col,
                show_head_trim: false,
            });
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(-0.8, 0.65, -19.2),
                    Vec3::new(0.75, 0.65, 0.35),
                ),
                color: metal_col,
                show_head_trim: false,
            });
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(3.2, 1.5, -25.0),
                    Vec3::new(1.4, 1.5, 0.55),
                ),
                color: wall_col,
                show_head_trim: true,
            });
            arena.colliders = arena.blocks.iter().map(|b| b.bounds).collect();
        }
        DrillKind::MicroAdjust => {
            arena.blocks.truncate(4);
            // Narrow horizontal head-level corridor walls
            arena.blocks.push(WorldBlock {
                bounds: Aabb::new(Vec3::new(-5.2, 0.0, -32.0), Vec3::new(-4.4, 3.4, 4.0)),
                color: wall_col,
                show_head_trim: true,
            });
            arena.blocks.push(WorldBlock {
                bounds: Aabb::new(Vec3::new(4.4, 0.0, -32.0), Vec3::new(5.2, 3.4, 4.0)),
                color: wall_col,
                show_head_trim: true,
            });
            arena.colliders = arena.blocks.iter().map(|b| b.bounds).collect();
        }
        DrillKind::DeadzoneStrafe => {
            arena.blocks.truncate(4);
            arena.colliders = arena.blocks.iter().map(|b| b.bounds).collect();
        }
        DrillKind::Gridshot(_) => {
            arena.blocks.truncate(4);
            arena.player_spawn = Vec3::ZERO;
            arena.blocks.push(WorldBlock {
                bounds: Aabb::from_center_extents(
                    Vec3::new(0.0, 2.2, -10.45),
                    Vec3::new(6.8, 3.2, 0.22),
                ),
                color: [0.09, 0.11, 0.14],
                show_head_trim: false,
            });
            arena.colliders = arena.blocks.iter().map(|b| b.bounds).collect();
        }
        DrillKind::FreeRange => {}
    }

    arena
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angle_hold_locks_movement_by_default_while_deadzone_and_angle_clear_move() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let strafe = ActionInputState {
            move_right: true,
            move_forward: true,
            ..Default::default()
        };

        let mut hold = DrillSession::new(
            DrillKind::AngleHold(AngleHoldPreset::MidAngle18m),
            RankTierBand::PlatDiamond,
            WeaponId::Rifle,
            ArmorRule::Standard150,
            60,
            60.0,
            &cfg,
        );
        // Sightline from spawn eye must remain unobstructed out to engagement distance (no foreground crate)
        let eye = Vec3::new(0.0, 1.66, 0.0);
        for wall in &hold.arena.colliders {
            assert!(
                wall.intersect_ray(eye, Vec3::NEG_Z, 17.5).is_none(),
                "AngleHold center sightline should not be blocked near spawn"
            );
        }
        let start_hold = hold.player.pos;
        for _ in 0..64 {
            hold.step_tick(strafe, 0.0, (Vec3::NEG_Z, Vec3::X, Vec3::Y), &cfg);
        }
        assert_eq!(hold.player.pos, start_hold);

        let mut clear = DrillSession::new(
            DrillKind::AngleClear,
            RankTierBand::PlatDiamond,
            WeaponId::Rifle,
            ArmorRule::Standard150,
            60,
            60.0,
            &cfg,
        );
        let start_clear = clear.player.pos;
        for _ in 0..64 {
            clear.step_tick(strafe, 0.0, (Vec3::NEG_Z, Vec3::X, Vec3::Y), &cfg);
        }
        assert!((clear.player.pos - start_clear).length() > 1.5);
    }

    #[test]
    fn all_five_drill_modes_initialize_and_simulate_cleanly() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        for kind in DrillKind::ALL {
            let mut session = DrillSession::new(
                kind,
                RankTierBand::PlatDiamond,
                WeaponId::Rifle,
                ArmorRule::Standard150,
                60,
                30.0,
                &cfg,
            );
            let input = ActionInputState {
                move_right: true,
                fire_just_pressed: true,
                fire_held: true,
                ..Default::default()
            };
            let ev = session.step_tick(input, 0.0, (Vec3::NEG_Z, Vec3::X, Vec3::Y), &cfg);
            assert!(ev.shot_fired);
            assert!(
                session.bots.iter().any(|b| b.active)
                    || session.gridshot_targets.iter().any(|t| t.active)
            );
        }
    }

    #[test]
    fn bot_quota_auto_completes_and_aimlabs_scoring_penalizes_misses() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let mut session = DrillSession::new(
            DrillKind::DeadzoneStrafe,
            RankTierBand::PlatDiamond,
            WeaponId::Rifle,
            ArmorRule::Standard150,
            0,
            0.0,
            &cfg,
        );
        session.reset_drill_configured(
            DrillKind::DeadzoneStrafe,
            DrillGoal::BotQuota(50),
            BotMovementMode::Static,
            0.0,
        );

        let fire_tap = ActionInputState {
            fire_just_pressed: true,
            fire_held: true,
            ..Default::default()
        };

        // Fire 2 deliberate misses: 1st in deadzone (-150 raw), 2nd moving (-250 raw) -> floored 0
        session.step_tick(fire_tap, 0.0, (Vec3::X, Vec3::NEG_Z, Vec3::Y), &cfg);
        assert_eq!(session.metrics.raw_score, 0.0);
        assert_eq!(session.metrics.streak, 0);

        // Aim cleanly at static head centers until 50 kills auto-completes quota
        let mut guard_ticks = 0_u32;
        while !session.is_finished() && guard_ticks < 20_000 {
            guard_ticks += 1;
            let eye = session.player.pos + Vec3::new(0.0, session.player.eye_height_m, 0.0);
            let bot = &session.bots[0];
            let can_shoot = bot.is_alive() && session.weapon.fire_cooldown_sec <= 0.0;
            let input = if can_shoot { fire_tap } else { ActionInputState::default() };
            let dir = if bot.is_alive() {
                (session.hitbox.head_world_center(bot.pos, bot.crouch_t) - eye).normalize()
            } else {
                Vec3::NEG_Z
            };
            let right = dir.cross(Vec3::Y).normalize_or_zero();
            let up = right.cross(dir).normalize_or_zero();
            session.step_tick(input, 0.0, (dir, right, up), &cfg);
            // Allow spread/recoil settle between clean taps
            session.weapon.firing_error_deg = 0.0;
        }
        assert!(session.is_finished(), "BotQuota(50) must finish at 50 kills");
        assert_eq!(session.metrics.kills, 50);
        assert!(session.metrics.raw_score > 50_000.0);
        assert!(session.metrics.score < session.metrics.raw_score as i32);
    }

    #[test]
    fn live_score_state_updates_cleanly_on_kills_and_misses() {
        let mut live = LiveScoreState::default();
        let d1 = live.on_kill(true, true, Some(220.0), 1, 1);
        assert!(d1 > 2000);
        assert_eq!(live.streak, 1);
        assert_eq!(live.last_kind, ScoreEventKind::KillHeadshot);
        assert_eq!(live.display_score, d1);

        let d2 = live.on_kill(false, false, Some(600.0), 2, 2);
        assert!(d2 >= 1100);
        assert_eq!(live.streak, 2);
        assert_eq!(live.best_streak, 2);
        assert!(live.display_score > d1);

        let m1 = live.on_miss(true, 2, 3);
        assert_eq!(m1, -150);
        assert_eq!(live.streak, 0);
        assert_eq!(live.last_kind, ScoreEventKind::MissDeadzone);

        let m2 = live.on_miss(false, 2, 4);
        assert_eq!(m2, -250);
        assert_eq!(live.last_kind, ScoreEventKind::MissMoving);
        assert!(live.display_score >= 0);
    }

    #[test]
    fn gridshot_1000_pops_maintain_3_unique_spheres_never_repeat_cell_and_finish() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let mut session = DrillSession::new(
            DrillKind::Gridshot(GridshotVariant::Ultimate),
            RankTierBand::PlatDiamond,
            WeaponId::Rifle,
            ArmorRule::Standard150,
            0,
            60.0,
            &cfg,
        );
        session.reset_drill_configured(
            DrillKind::Gridshot(GridshotVariant::Ultimate),
            DrillGoal::Endless,
            BotMovementMode::Static,
            0.0,
        );

        let eye = Vec3::new(0.0, 1.66, 0.0);
        let fire_tap = ActionInputState {
            fire_just_pressed: true,
            fire_held: true,
            ..Default::default()
        };

        for _ in 0..1000 {
            let active_count = session.gridshot_targets.iter().filter(|t| t.active).count();
            assert_eq!(active_count, 3, "Gridshot must always have 3 active spheres");
            let c0 = session.gridshot_targets[0].cell_idx;
            let c1 = session.gridshot_targets[1].cell_idx;
            let c2 = session.gridshot_targets[2].cell_idx;
            assert!(c0 != c1 && c1 != c2 && c0 != c2, "no two spheres in same cell");

            let target = session.gridshot_targets[0];
            let old_cell = target.cell_idx;
            let dir = (target.pos - eye).normalize();
            let right = dir.cross(Vec3::Y).normalize();
            let up = right.cross(dir).normalize();
            let ev = session.step_tick(fire_tap, 0.0, (dir, right, up), &cfg);
            assert!(ev.kill, "1-tap sphere hit must destroy immediately");
            assert_ne!(
                session.gridshot_targets[0].cell_idx, old_cell,
                "respawned sphere must never spawn in just-clicked cell"
            );
        }

        // Verify 50 Targets and 60s Timed auto-finish cleanly
        session.reset_drill_configured(
            DrillKind::Gridshot(GridshotVariant::Speed),
            DrillGoal::BotQuota(50),
            BotMovementMode::Static,
            0.0,
        );
        for _ in 0..50 {
            let dir = (session.gridshot_targets[0].pos - eye).normalize();
            let right = dir.cross(Vec3::Y).normalize();
            let up = right.cross(dir).normalize();
            session.step_tick(fire_tap, 0.0, (dir, right, up), &cfg);
        }
        assert!(session.is_finished(), "Gridshot 50 Targets must auto-finish");

        session.reset_drill_configured(
            DrillKind::Gridshot(GridshotVariant::Precision),
            DrillGoal::Timed(60),
            BotMovementMode::Static,
            60.0,
        );
        for _ in 0..(60 * 128) {
            session.step_tick(ActionInputState::default(), 0.0, (Vec3::NEG_Z, Vec3::X, Vec3::Y), &cfg);
        }
        assert!(session.is_finished(), "Gridshot 60s Timed must auto-finish");
    }
}
