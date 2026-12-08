use glam::{Vec2, Vec3};

use crate::sim::weapons::FastRng;

pub const MAX_BOTS: usize = 8;
pub const LATENCY_RING_CAP: usize = 32;

/// Selectable enemy bot movement behavior mode (`Static` | `Strafe` | `Peeks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BotMovementMode {
    Static,
    Strafe,
    HumanizedPeeks,
}

impl BotMovementMode {
    pub const ALL: [Self; 3] = [Self::Static, Self::Strafe, Self::HumanizedPeeks];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Static => "Static",
            Self::Strafe => "Strafe",
            Self::HumanizedPeeks => "Peeks",
        }
    }

    #[must_use]
    pub const fn key_id(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Strafe => "strafe",
            Self::HumanizedPeeks => "peeks",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Static => Self::Strafe,
            Self::Strafe => Self::HumanizedPeeks,
            Self::HumanizedPeeks => Self::Static,
        }
    }
}

/// Competitive skill bands controlling bot peek frequencies, timing windows, and lethality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RankTierBand {
    IronBronze,
    SilverGold,
    PlatDiamond,
    AscendantImmortal,
    Radiant,
}

impl RankTierBand {
    pub const ALL: [Self; 5] = [
        Self::IronBronze,
        Self::SilverGold,
        Self::PlatDiamond,
        Self::AscendantImmortal,
        Self::Radiant,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::IronBronze => "Iron - Bronze",
            Self::SilverGold => "Silver - Gold",
            Self::PlatDiamond => "Plat - Diamond",
            Self::AscendantImmortal => "Ascendant - Immortal",
            Self::Radiant => "Radiant",
        }
    }

    /// Returns exact tier-calibrated peek timing windows & behavior probabilities.
    #[must_use]
    pub fn ai_profile(self, jiggle_scale: f32, counter_boost: f32) -> TierAiProfile {
        let scale = jiggle_scale.clamp(0.75, 1.25);
        let boost = counter_boost.clamp(0.0, 0.25);
        match self {
            Self::IronBronze => TierAiProfile {
                jiggle_min_sec: 0.380 * scale,
                jiggle_max_sec: 0.500 * scale,
                wide_speed_ratio: 0.59,
                stop_decel_mult: 0.72,
                pause_min_sec: 1.05,
                pause_max_sec: 1.75,
                reaction_sec: 0.62,
                shoulder_prob: 0.05,
                jump_prob: 0.0,
                wide_prob: 0.45,
                counter_prob: 0.0,
                trade_prob: 0.0,
            },
            Self::SilverGold => TierAiProfile {
                jiggle_min_sec: 0.250 * scale,
                jiggle_max_sec: 0.320 * scale,
                wide_speed_ratio: 0.92,
                stop_decel_mult: 0.85,
                pause_min_sec: 0.70,
                pause_max_sec: 1.25,
                reaction_sec: 0.46,
                shoulder_prob: 0.12,
                jump_prob: 0.06,
                wide_prob: 0.38,
                counter_prob: (0.08 + boost * 0.5).min(0.45),
                trade_prob: 0.05,
            },
            Self::PlatDiamond => TierAiProfile {
                jiggle_min_sec: 0.180 * scale,
                jiggle_max_sec: 0.230 * scale,
                wide_speed_ratio: 1.00,
                stop_decel_mult: 1.00,
                pause_min_sec: 0.45,
                pause_max_sec: 0.90,
                reaction_sec: 0.35,
                shoulder_prob: 0.18,
                jump_prob: 0.12,
                wide_prob: 0.28,
                counter_prob: (0.16 + boost).min(0.55),
                trade_prob: 0.14,
            },
            Self::AscendantImmortal => TierAiProfile {
                jiggle_min_sec: 0.150 * scale,
                jiggle_max_sec: 0.190 * scale,
                wide_speed_ratio: 1.00,
                stop_decel_mult: 1.15,
                pause_min_sec: 0.30,
                pause_max_sec: 0.68,
                reaction_sec: 0.26,
                shoulder_prob: 0.20,
                jump_prob: 0.14,
                wide_prob: 0.22,
                counter_prob: (0.24 + boost).min(0.60),
                trade_prob: 0.26,
            },
            Self::Radiant => TierAiProfile {
                jiggle_min_sec: 0.140 * scale,
                jiggle_max_sec: 0.175 * scale,
                wide_speed_ratio: 1.00,
                stop_decel_mult: 1.25,
                pause_min_sec: 0.20,
                pause_max_sec: 0.52,
                reaction_sec: 0.20,
                shoulder_prob: 0.22,
                jump_prob: 0.15,
                wide_prob: 0.20,
                counter_prob: (0.30 + boost).min(0.65),
                trade_prob: 0.35,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TierAiProfile {
    pub jiggle_min_sec: f32,
    pub jiggle_max_sec: f32,
    pub wide_speed_ratio: f32,
    pub stop_decel_mult: f32,
    pub pause_min_sec: f32,
    pub pause_max_sec: f32,
    pub reaction_sec: f32,
    pub shoulder_prob: f32,
    pub jump_prob: f32,
    pub wide_prob: f32,
    pub counter_prob: f32,
    pub trade_prob: f32,
}

/// All 6 humanized peek archetypes executed by the bot FSM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeekKind {
    Jiggle,
    WideSwing,
    Shoulder,
    JumpPeek,
    CounterPeek,
    TradeSwing,
}

/// Finite state machine phases for an individual bot agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotPhase {
    HoldingStatic,
    OpenStrafe,
    WaitingInCover,
    PeekingOut,
    HoldingExposed,
    Retreating,
    Respawning,
}

/// Compact render snapshot pushed into each bot's fixed peeker's advantage buffer.
#[derive(Debug, Clone, Copy)]
pub struct BotRenderSnapshot {
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub yaw_rad: f32,
    pub crouch_t: f32,
    pub stride_phase: f32,
    pub stride_amp: f32,
    pub alive: bool,
    pub exposed: bool,
}

impl Default for BotRenderSnapshot {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            prev_pos: Vec3::ZERO,
            yaw_rad: 0.0,
            crouch_t: 0.0,
            stride_phase: 0.0,
            stride_amp: 0.0,
            alive: false,
            exposed: false,
        }
    }
}

/// Context passed from the simulation into bot AI ticks without heap allocations.
#[derive(Debug, Clone, Copy)]
pub struct BotTickContext {
    pub dt: f32,
    pub tick_index: u64,
    pub tier: RankTierBand,
    pub jiggle_scale: f32,
    pub counter_boost: f32,
    pub player_pos: Vec3,
    pub player_vel_xz: Vec2,
    pub player_in_deadzone: bool,
    pub max_hp: f32,
}

/// Zero-allocation humanized bot agent with analytical peek FSM and latency buffer.
#[derive(Debug, Clone)]
pub struct BotAgent {
    pub active: bool,
    pub static_angle_hold: bool,
    pub movement_mode: BotMovementMode,
    pub cover_pos: Vec3,
    pub peek_dir: Vec3,
    pub strafe_half_span_m: f32,
    pub strafe_dir_sign: f32,
    pub strafe_vel_x: f32,
    pub wide_dist_m: f32,
    pub jiggle_dist_m: f32,
    pub shoulder_dist_m: f32,

    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub vel: Vec3,
    pub grounded: bool,
    pub yaw_rad: f32,
    pub crouch_t: f32,
    pub stride_phase: f32,
    pub stride_amp: f32,
    pub hp: f32,
    pub max_hp: f32,

    pub phase: BotPhase,
    pub peek_kind: PeekKind,
    pub phase_timer: f32,
    pub exposure_target_sec: f32,
    pub target_offset_m: f32,
    pub jiggle_repeats_left: u8,
    pub reaction_elapsed_sec: f32,
    pub burst_shots_left: u8,
    pub burst_cooldown_sec: f32,
    pub trade_partner: Option<usize>,
    pub trade_trigger_pending: bool,
    pub exposed_since_tick: Option<u64>,

    pub rng: FastRng,
    history: [BotRenderSnapshot; LATENCY_RING_CAP],
    history_head: usize,
    history_len: usize,
}

impl Default for BotAgent {
    fn default() -> Self {
        Self::inactive(1)
    }
}

impl BotAgent {
    #[must_use]
    pub fn inactive(seed: u64) -> Self {
        Self {
            active: false,
            static_angle_hold: false,
            movement_mode: BotMovementMode::HumanizedPeeks,
            cover_pos: Vec3::ZERO,
            peek_dir: Vec3::X,
            strafe_half_span_m: 1.8,
            strafe_dir_sign: 1.0,
            strafe_vel_x: 0.0,
            wide_dist_m: 1.9,
            jiggle_dist_m: 0.48,
            shoulder_dist_m: 0.24,
            pos: Vec3::ZERO,
            prev_pos: Vec3::ZERO,
            vel: Vec3::ZERO,
            grounded: true,
            yaw_rad: 0.0,
            crouch_t: 0.0,
            stride_phase: 0.0,
            stride_amp: 0.0,
            hp: 0.0,
            max_hp: 150.0,
            phase: BotPhase::Respawning,
            peek_kind: PeekKind::Jiggle,
            phase_timer: 0.0,
            exposure_target_sec: 0.20,
            target_offset_m: 0.0,
            jiggle_repeats_left: 0,
            reaction_elapsed_sec: 0.0,
            burst_shots_left: 0,
            burst_cooldown_sec: 0.0,
            trade_partner: None,
            trade_trigger_pending: false,
            exposed_since_tick: None,
            rng: FastRng::new(seed),
            history: [BotRenderSnapshot::default(); LATENCY_RING_CAP],
            history_head: 0,
            history_len: 0,
        }
    }

    pub fn spawn_peeker(
        &mut self,
        cover_pos: Vec3,
        peek_dir: Vec3,
        wide_dist_m: f32,
        max_hp: f32,
        initial_delay_sec: f32,
        trade_partner: Option<usize>,
    ) {
        self.active = true;
        self.static_angle_hold = false;
        self.movement_mode = BotMovementMode::HumanizedPeeks;
        self.cover_pos = cover_pos;
        self.peek_dir = peek_dir.normalize_or_zero();
        self.wide_dist_m = wide_dist_m;
        self.jiggle_dist_m = 0.46;
        self.shoulder_dist_m = 0.25;
        self.pos = cover_pos;
        self.prev_pos = cover_pos;
        self.vel = Vec3::ZERO;
        self.strafe_vel_x = 0.0;
        self.grounded = true;
        self.crouch_t = 0.0;
        self.stride_phase = 0.0;
        self.stride_amp = 0.0;
        self.hp = max_hp;
        self.max_hp = max_hp;
        self.phase = BotPhase::WaitingInCover;
        self.peek_kind = PeekKind::Jiggle;
        self.phase_timer = initial_delay_sec;
        self.exposure_target_sec = 0.20;
        self.target_offset_m = 0.0;
        self.jiggle_repeats_left = 0;
        self.reaction_elapsed_sec = 0.0;
        self.burst_shots_left = 0;
        self.burst_cooldown_sec = 0.0;
        self.trade_partner = trade_partner;
        self.trade_trigger_pending = false;
        self.exposed_since_tick = None;
        self.reset_history();
    }

    pub fn spawn_static_holder(&mut self, pos: Vec3, crouch: bool, max_hp: f32) {
        self.active = true;
        self.static_angle_hold = true;
        self.movement_mode = BotMovementMode::Static;
        self.cover_pos = pos;
        self.peek_dir = Vec3::X;
        self.pos = pos;
        self.prev_pos = pos;
        self.vel = Vec3::ZERO;
        self.strafe_vel_x = 0.0;
        self.grounded = true;
        self.crouch_t = if crouch { 1.0 } else { 0.0 };
        self.stride_phase = 0.0;
        self.stride_amp = 0.0;
        self.hp = max_hp;
        self.max_hp = max_hp;
        self.phase = BotPhase::HoldingStatic;
        self.peek_kind = PeekKind::WideSwing;
        self.exposed_since_tick = Some(0);
        self.reset_history();
    }

    /// Spawns an open-lane counter-strafing bot using 1:1 VALORANT `5.4 m/s` speed & 300-900ms windows.
    pub fn spawn_strafer(
        &mut self,
        center_pos: Vec3,
        strafe_axis: Vec3,
        half_span_m: f32,
        max_hp: f32,
    ) {
        self.active = true;
        self.static_angle_hold = false;
        self.movement_mode = BotMovementMode::Strafe;
        self.cover_pos = center_pos;
        self.peek_dir = strafe_axis.normalize_or_zero();
        self.strafe_half_span_m = half_span_m.max(0.4);
        self.strafe_dir_sign = if self.rng.next_f32() < 0.5 { -1.0 } else { 1.0 };
        self.strafe_vel_x = 0.0;
        self.pos = center_pos;
        self.prev_pos = center_pos;
        self.vel = Vec3::ZERO;
        self.grounded = true;
        self.crouch_t = 0.0;
        self.stride_phase = 0.0;
        self.stride_amp = 0.0;
        self.hp = max_hp;
        self.max_hp = max_hp;
        self.phase = BotPhase::OpenStrafe;
        self.phase_timer = self.rng.range_f32(0.35, 0.75);
        self.trade_partner = None;
        self.trade_trigger_pending = false;
        self.exposed_since_tick = Some(0);
        self.reset_history();
    }

    fn reset_history(&mut self) {
        let snap = BotRenderSnapshot {
            pos: self.pos,
            prev_pos: self.prev_pos,
            yaw_rad: self.yaw_rad,
            crouch_t: self.crouch_t,
            stride_phase: self.stride_phase,
            stride_amp: self.stride_amp,
            alive: self.is_alive(),
            exposed: self.is_exposed(),
        };
        self.history.fill(snap);
        self.history_head = 0;
        self.history_len = LATENCY_RING_CAP;
    }

    fn push_history(&mut self) {
        let snap = BotRenderSnapshot {
            pos: self.pos,
            prev_pos: self.prev_pos,
            yaw_rad: self.yaw_rad,
            crouch_t: self.crouch_t,
            stride_phase: self.stride_phase,
            stride_amp: self.stride_amp,
            alive: self.is_alive(),
            exposed: self.is_exposed(),
        };
        self.history[self.history_head] = snap;
        self.history_head = (self.history_head + 1) % LATENCY_RING_CAP;
        if self.history_len < LATENCY_RING_CAP {
            self.history_len += 1;
        }
    }

    /// Samples bot state delayed by the configurable Peeker's Advantage latency buffer (`0..=120 ms`).
    #[must_use]
    pub fn delayed_snapshot(&self, peeker_latency_ms: u32) -> BotRenderSnapshot {
        if !self.active || self.history_len == 0 {
            return BotRenderSnapshot::default();
        }
        let ticks_back = ((peeker_latency_ms.min(120) as f32) / 7.8125).round() as usize;
        let clamped_back = ticks_back.min(self.history_len.saturating_sub(1));
        let idx = (self.history_head + LATENCY_RING_CAP - 1 - clamped_back) % LATENCY_RING_CAP;
        let mut snap = self.history[idx];
        // Client-side death is immediate so confirmed shots never show ghosted dead bots.
        if !self.is_alive() {
            snap.alive = false;
        }
        snap
    }

    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.active && self.hp > 0.0 && self.phase != BotPhase::Respawning
    }

    #[must_use]
    pub fn is_exposed(&self) -> bool {
        matches!(
            self.phase,
            BotPhase::HoldingStatic
                | BotPhase::OpenStrafe
                | BotPhase::PeekingOut
                | BotPhase::HoldingExposed
        ) || (self.pos - self.cover_pos).length() > 0.22
    }

    pub fn kill(&mut self, respawn_sec: f32) {
        self.hp = 0.0;
        self.vel = Vec3::ZERO;
        self.phase = BotPhase::Respawning;
        self.phase_timer = respawn_sec;
        self.exposed_since_tick = None;
    }

    /// Triggers an immediate trade swing from a staggered partner bot.
    pub fn trigger_trade_swing(&mut self, wide_dist: f32) {
        if !self.is_alive() || self.static_angle_hold {
            return;
        }
        if self.phase == BotPhase::WaitingInCover {
            self.peek_kind = PeekKind::TradeSwing;
            self.target_offset_m = wide_dist;
            self.phase = BotPhase::PeekingOut;
            self.phase_timer = 0.0;
            self.exposure_target_sec = 0.35;
            self.reaction_elapsed_sec = 0.0;
            self.burst_shots_left = 3;
            self.burst_cooldown_sec = 0.0;
        }
    }

    /// Advances one 128 Hz AI tick. Returns `true` if the bot fired a lethal/tagging burst shot at the player.
    pub fn step_tick(&mut self, ctx: BotTickContext) -> bool {
        if !self.active {
            return false;
        }
        self.prev_pos = self.pos;
        if (self.max_hp - ctx.max_hp).abs() > 0.1 {
            self.max_hp = ctx.max_hp;
            if self.hp > 0.0 {
                self.hp = ctx.max_hp;
            }
        }

        // Face player cleanly
        let to_player = ctx.player_pos - self.pos;
        self.yaw_rad = to_player.x.atan2(to_player.z);

        let profile = ctx.tier.ai_profile(ctx.jiggle_scale, ctx.counter_boost);
        let mut fired_at_player = false;

        match self.phase {
            BotPhase::Respawning => {
                self.phase_timer -= ctx.dt;
                if self.phase_timer <= 0.0 {
                    self.hp = ctx.max_hp;
                    self.pos = self.cover_pos;
                    self.prev_pos = self.cover_pos;
                    self.vel = Vec3::ZERO;
                    self.strafe_vel_x = 0.0;
                    self.grounded = true;
                    self.crouch_t = 0.0;
                    match self.movement_mode {
                        BotMovementMode::Static => {
                            self.phase = BotPhase::HoldingStatic;
                            self.exposed_since_tick = Some(ctx.tick_index);
                        }
                        BotMovementMode::Strafe => {
                            self.phase = BotPhase::OpenStrafe;
                            self.strafe_dir_sign = if self.rng.next_f32() < 0.5 { -1.0 } else { 1.0 };
                            self.phase_timer = random_strafe_window_sec(ctx.tier, &mut self.rng);
                            self.exposed_since_tick = Some(ctx.tick_index);
                        }
                        BotMovementMode::HumanizedPeeks => {
                            if self.static_angle_hold {
                                self.phase = BotPhase::HoldingStatic;
                                self.exposed_since_tick = Some(ctx.tick_index);
                            } else {
                                self.phase = BotPhase::WaitingInCover;
                                self.phase_timer = self
                                    .rng
                                    .range_f32(profile.pause_min_sec, profile.pause_max_sec);
                            }
                        }
                    }
                }
            }
            BotPhase::HoldingStatic => {
                self.vel = Vec3::ZERO;
                // Static holders track player presence without leaving their angle
                if self.exposed_since_tick.is_none() {
                    self.exposed_since_tick = Some(ctx.tick_index);
                }
            }
            BotPhase::OpenStrafe => {
                if self.exposed_since_tick.is_none() {
                    self.exposed_since_tick = Some(ctx.tick_index);
                }
                self.phase_timer -= ctx.dt;
                let offset = (self.pos - self.cover_pos).dot(self.peek_dir);
                if (offset >= self.strafe_half_span_m && self.strafe_dir_sign > 0.0)
                    || (offset <= -self.strafe_half_span_m && self.strafe_dir_sign < 0.0)
                    || self.phase_timer <= 0.0
                {
                    self.strafe_dir_sign = if offset >= self.strafe_half_span_m {
                        -1.0
                    } else if offset <= -self.strafe_half_span_m {
                        1.0
                    } else {
                        -self.strafe_dir_sign
                    };
                    self.phase_timer = random_strafe_window_sec(ctx.tier, &mut self.rng);
                }

                let target_v = 5.4 * self.strafe_dir_sign;
                let dv = target_v - self.strafe_vel_x;
                let reversing = self.strafe_vel_x * self.strafe_dir_sign < -0.05;
                let rate = if reversing { 50.76 } else { 44.0 };
                let max_dv = rate * ctx.dt;
                if dv.abs() <= max_dv {
                    self.strafe_vel_x = target_v;
                } else {
                    self.strafe_vel_x += dv.signum() * max_dv;
                }
                let next_offset = (offset + self.strafe_vel_x * ctx.dt)
                    .clamp(-self.strafe_half_span_m, self.strafe_half_span_m);
                self.pos = self.cover_pos + self.peek_dir * next_offset;
                self.vel = self.peek_dir * self.strafe_vel_x;
            }
            BotPhase::WaitingInCover => {
                self.pos = self.cover_pos;
                self.vel = Vec3::ZERO;
                self.phase_timer -= ctx.dt;

                // Counter-peek check: if player is actively strafing fast, swing into off-timing
                let player_moving_fast = ctx.player_vel_xz.length() > 2.2;
                let counter_trigger = player_moving_fast
                    && self.phase_timer < 0.25
                    && self.rng.next_f32() < profile.counter_prob;

                if self.phase_timer <= 0.0 || counter_trigger {
                    self.choose_next_peek(&profile, counter_trigger);
                }
            }
            BotPhase::PeekingOut => {
                if self.exposed_since_tick.is_none()
                    && (self.pos - self.cover_pos).length() > 0.20
                {
                    self.exposed_since_tick = Some(ctx.tick_index);
                }

                let move_speed = self.peek_move_speed(&profile);
                let target_pos = self.cover_pos + self.peek_dir * self.target_offset_m;
                let delta = target_pos - self.pos;
                let dist_xz = Vec2::new(delta.x, delta.z).length();

                if self.peek_kind == PeekKind::JumpPeek && self.grounded && self.phase_timer < 0.02
                {
                    self.vel.y = 6.95;
                    self.grounded = false;
                }

                if dist_xz > 0.04 {
                    let dir_xz = Vec2::new(delta.x, delta.z) / dist_xz;
                    let step = (move_speed * ctx.dt).min(dist_xz);
                    self.pos.x += dir_xz.x * step;
                    self.pos.z += dir_xz.y * step;
                    self.vel.x = dir_xz.x * move_speed;
                    self.vel.z = dir_xz.y * move_speed;
                } else {
                    self.vel.x = 0.0;
                    self.vel.z = 0.0;
                    self.phase_timer += ctx.dt;

                    if matches!(self.peek_kind, PeekKind::Jiggle | PeekKind::Shoulder) {
                        if self.phase_timer >= self.exposure_target_sec {
                            self.phase = BotPhase::Retreating;
                            self.phase_timer = 0.0;
                        }
                    } else if self.peek_kind == PeekKind::JumpPeek {
                        if self.grounded && self.phase_timer > 0.08 {
                            self.phase = BotPhase::Retreating;
                            self.phase_timer = 0.0;
                        }
                    } else {
                        // WideSwing / CounterPeek / TradeSwing settle into deadzone & hold to fire
                        self.phase = BotPhase::HoldingExposed;
                        self.phase_timer = 0.0;
                        self.reaction_elapsed_sec = 0.0;
                    }
                }

                if !self.grounded {
                    self.vel.y -= 21.0 * ctx.dt;
                    self.pos.y += self.vel.y * ctx.dt;
                    if self.pos.y <= self.cover_pos.y {
                        self.pos.y = self.cover_pos.y;
                        self.vel.y = 0.0;
                        self.grounded = true;
                    }
                }
            }
            BotPhase::HoldingExposed => {
                self.vel = Vec3::ZERO;
                self.reaction_elapsed_sec += ctx.dt;
                if self.reaction_elapsed_sec >= profile.reaction_sec && self.burst_shots_left > 0
                {
                    self.burst_cooldown_sec -= ctx.dt;
                    if self.burst_cooldown_sec <= 0.0 {
                        self.burst_shots_left -= 1;
                        self.burst_cooldown_sec = 0.11;
                        fired_at_player = true;
                    }
                }
                if self.burst_shots_left == 0 && self.reaction_elapsed_sec > profile.reaction_sec + 0.18
                {
                    self.phase = BotPhase::Retreating;
                    self.phase_timer = 0.0;
                }
            }
            BotPhase::Retreating => {
                let speed = 5.4;
                let delta = self.cover_pos - self.pos;
                let dist_xz = Vec2::new(delta.x, delta.z).length();
                if dist_xz > 0.05 {
                    let dir_xz = Vec2::new(delta.x, delta.z) / dist_xz;
                    let step = (speed * ctx.dt).min(dist_xz);
                    self.pos.x += dir_xz.x * step;
                    self.pos.z += dir_xz.y * step;
                    self.vel.x = dir_xz.x * speed;
                    self.vel.z = dir_xz.y * speed;
                } else {
                    self.pos = self.cover_pos;
                    self.vel = Vec3::ZERO;
                    self.exposed_since_tick = None;

                    if self.peek_kind == PeekKind::Jiggle && self.jiggle_repeats_left > 0 {
                        self.jiggle_repeats_left -= 1;
                        if self.jiggle_repeats_left == 0 {
                            // Commit to a wide swing after jiggling 1–3x
                            self.peek_kind = PeekKind::WideSwing;
                            self.target_offset_m = self.wide_dist_m;
                            self.phase = BotPhase::PeekingOut;
                            self.phase_timer = 0.0;
                            self.burst_shots_left = 3;
                            self.burst_cooldown_sec = 0.0;
                        } else {
                            self.phase = BotPhase::PeekingOut;
                            self.phase_timer = 0.0;
                            self.exposure_target_sec = self
                                .rng
                                .range_f32(profile.jiggle_min_sec, profile.jiggle_max_sec);
                        }
                    } else {
                        self.phase = BotPhase::WaitingInCover;
                        self.phase_timer = self
                            .rng
                            .range_f32(profile.pause_min_sec, profile.pause_max_sec);
                    }
                }

                if !self.grounded {
                    self.vel.y -= 21.0 * ctx.dt;
                    self.pos.y += self.vel.y * ctx.dt;
                    if self.pos.y <= self.cover_pos.y {
                        self.pos.y = self.cover_pos.y;
                        self.vel.y = 0.0;
                        self.grounded = true;
                    }
                }
            }
        }

        let speed_xz = Vec2::new(self.vel.x, self.vel.z).length();
        let target_amp = if self.grounded && speed_xz > 0.25 {
            (speed_xz / 5.4).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.stride_amp += (target_amp - self.stride_amp) * (ctx.dt * 18.0).min(1.0);
        if self.stride_amp > 0.02 {
            self.stride_phase =
                (self.stride_phase + ctx.dt * (6.5 + speed_xz * 1.35)).rem_euclid(std::f32::consts::TAU);
        }

        self.push_history();
        fired_at_player
    }

    fn choose_next_peek(&mut self, profile: &TierAiProfile, counter_triggered: bool) {
        self.phase = BotPhase::PeekingOut;
        self.phase_timer = 0.0;
        self.reaction_elapsed_sec = 0.0;
        self.burst_cooldown_sec = 0.0;
        self.exposed_since_tick = None;

        if counter_triggered {
            self.peek_kind = PeekKind::CounterPeek;
            self.target_offset_m = self.wide_dist_m * 0.9;
            self.burst_shots_left = 3;
            return;
        }

        let r = self.rng.next_f32();
        if self.trade_partner.is_some() && r < profile.trade_prob {
            self.peek_kind = PeekKind::TradeSwing;
            self.target_offset_m = self.wide_dist_m;
            self.burst_shots_left = 3;
            self.trade_trigger_pending = true;
        } else if r < profile.trade_prob + profile.shoulder_prob {
            self.peek_kind = PeekKind::Shoulder;
            self.target_offset_m = self.shoulder_dist_m;
            self.exposure_target_sec = self.rng.range_f32(0.050, 0.090);
            self.burst_shots_left = 0;
        } else if r < profile.trade_prob + profile.shoulder_prob + profile.jump_prob {
            self.peek_kind = PeekKind::JumpPeek;
            self.target_offset_m = self.wide_dist_m * 0.72;
            self.burst_shots_left = 0;
        } else if r
            < profile.trade_prob + profile.shoulder_prob + profile.jump_prob + profile.wide_prob
        {
            self.peek_kind = PeekKind::WideSwing;
            self.target_offset_m = self.wide_dist_m;
            self.burst_shots_left = 3;
        } else {
            self.peek_kind = PeekKind::Jiggle;
            self.target_offset_m = self.jiggle_dist_m;
            self.exposure_target_sec = self
                .rng
                .range_f32(profile.jiggle_min_sec, profile.jiggle_max_sec);
            self.jiggle_repeats_left = (self.rng.next_u64() % 3) as u8 + 1;
            self.burst_shots_left = 0;
        }
    }

    fn peek_move_speed(&self, profile: &TierAiProfile) -> f32 {
        let base_rifle = 5.4;
        match self.peek_kind {
            PeekKind::WideSwing | PeekKind::CounterPeek | PeekKind::TradeSwing => {
                base_rifle * profile.wide_speed_ratio
            }
            PeekKind::Jiggle | PeekKind::Shoulder | PeekKind::JumpPeek => base_rifle,
        }
    }
}

fn random_strafe_window_sec(tier: RankTierBand, rng: &mut FastRng) -> f32 {
    let (min_s, max_s) = match tier {
        RankTierBand::IronBronze => (0.58, 0.90),
        RankTierBand::SilverGold => (0.46, 0.78),
        RankTierBand::PlatDiamond => (0.38, 0.68),
        RankTierBand::AscendantImmortal => (0.32, 0.56),
        RankTierBand::Radiant => (0.30, 0.48),
    };
    rng.range_f32(min_s, max_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_tier_jiggle_windows_match_specification_bounds() {
        let ib = RankTierBand::IronBronze.ai_profile(1.0, 0.0);
        assert!((ib.jiggle_min_sec - 0.380).abs() < 1e-4);
        assert!((ib.jiggle_max_sec - 0.500).abs() < 1e-4);

        let sg = RankTierBand::SilverGold.ai_profile(1.0, 0.0);
        assert!((sg.jiggle_min_sec - 0.250).abs() < 1e-4);
        assert!((sg.jiggle_max_sec - 0.320).abs() < 1e-4);

        let pd = RankTierBand::PlatDiamond.ai_profile(1.0, 0.0);
        assert!((pd.jiggle_min_sec - 0.180).abs() < 1e-4);
        assert!((pd.jiggle_max_sec - 0.230).abs() < 1e-4);

        let ai = RankTierBand::AscendantImmortal.ai_profile(1.0, 0.0);
        assert!((ai.jiggle_min_sec - 0.150).abs() < 1e-4);
        assert!((ai.jiggle_max_sec - 0.190).abs() < 1e-4);

        let rad = RankTierBand::Radiant.ai_profile(1.0, 0.0);
        assert!((rad.jiggle_min_sec - 0.140).abs() < 1e-4);
        assert!((rad.jiggle_max_sec - 0.175).abs() < 1e-4);
    }

    #[test]
    fn bot_fsm_transitions_and_peeker_latency_buffer_work_deterministically() {
        let mut bot = BotAgent::inactive(42);
        bot.spawn_peeker(
            Vec3::new(-4.0, 0.0, -20.0),
            Vec3::X,
            1.8,
            150.0,
            0.05,
            None,
        );
        assert_eq!(bot.phase, BotPhase::WaitingInCover);

        let mut saw_peek = false;
        let mut saw_retreat_or_hold = false;
        for tick in 0..400 {
            let ctx = BotTickContext {
                dt: 1.0 / 128.0,
                tick_index: tick,
                tier: RankTierBand::PlatDiamond,
                jiggle_scale: 1.0,
                counter_boost: 0.0,
                player_pos: Vec3::ZERO,
                player_vel_xz: Vec2::ZERO,
                player_in_deadzone: true,
                max_hp: 150.0,
            };
            bot.step_tick(ctx);
            if bot.phase == BotPhase::PeekingOut {
                saw_peek = true;
            }
            if matches!(bot.phase, BotPhase::HoldingExposed | BotPhase::Retreating) {
                saw_retreat_or_hold = true;
            }
        }
        assert!(saw_peek);
        assert!(saw_retreat_or_hold);

        let lan = bot.delayed_snapshot(0);
        let online_101 = bot.delayed_snapshot(101);
        assert!(lan.alive);
        assert!(online_101.alive);
    }

    #[test]
    fn bot_movement_modes_static_strafe_and_peeks_behave_cleanly() {
        let ctx = BotTickContext {
            dt: 1.0 / 128.0,
            tick_index: 1,
            tier: RankTierBand::PlatDiamond,
            jiggle_scale: 1.0,
            counter_boost: 0.0,
            player_pos: Vec3::ZERO,
            player_vel_xz: Vec2::ZERO,
            player_in_deadzone: true,
            max_hp: 150.0,
        };

        let mut static_bot = BotAgent::inactive(7);
        static_bot.spawn_static_holder(Vec3::new(0.0, 0.0, -18.0), false, 150.0);
        for t in 1..=256 {
            static_bot.step_tick(BotTickContext { tick_index: t, ..ctx });
        }
        assert_eq!(static_bot.pos, Vec3::new(0.0, 0.0, -18.0));

        let mut strafer = BotAgent::inactive(19);
        strafer.spawn_strafer(Vec3::new(0.0, 0.0, -18.0), Vec3::X, 2.2, 150.0);
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut sign_flips = 0_u32;
        let mut prev_sign = 0_i8;
        for t in 1..=512 {
            strafer.step_tick(BotTickContext { tick_index: t, ..ctx });
            min_x = min_x.min(strafer.pos.x);
            max_x = max_x.max(strafer.pos.x);
            let s = if strafer.vel.x > 0.5 {
                1
            } else if strafer.vel.x < -0.5 {
                -1
            } else {
                0
            };
            if s != 0 && s != prev_sign {
                if prev_sign != 0 {
                    sign_flips += 1;
                }
                prev_sign = s;
            }
        }
        assert!(
            min_x >= -2.21 && max_x <= 2.21,
            "strafe stayed inside lane [{min_x}, {max_x}]"
        );
        assert!(max_x - min_x > 1.2, "strafer must traverse lane");
        assert!(sign_flips >= 2, "strafer should reverse cleanly multiple times");
    }
}
