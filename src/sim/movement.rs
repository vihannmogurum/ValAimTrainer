use glam::{Vec2, Vec3};

use crate::config::{AgentConfig, MovementConfig};
use crate::input::ActionInputState;
use crate::sim::hitbox::Aabb;

/// Mode-gated player movement policy enforcing drill constraints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MovementPolicy {
    /// Player remains anchored at spawn (default for Angle Hold & static calibration).
    Locked { allow_crouch: bool },
    /// Full 128-tick physics clamped within a clean horizontal strafe lane.
    BoundedStrafe {
        min_x: f32,
        max_x: f32,
        min_z: f32,
        max_z: f32,
    },
    /// Unrestricted arena movement with cover collision.
    FreeArena,
}

/// World collision bounds passed into each movement simulation tick.
#[derive(Debug, Clone, Copy)]
pub struct MovementWorld<'a> {
    pub colliders: &'a [Aabb],
    pub bounds: Aabb,
    pub policy: MovementPolicy,
}

/// 128 Hz player movement state matching VALORANT's acceleration, braking, deadzone, and tagging.
#[derive(Debug, Clone)]
pub struct PlayerMovementState {
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub vel: Vec3,
    pub grounded: bool,
    pub crouched: bool,
    pub crouch_t: f32,
    pub eye_height_m: f32,
    pub prev_eye_height_m: f32,
    pub tagging_timer_sec: f32,
    pub tagging_slow_factor: f32,
    pub collision_radius_m: f32,
    pub standing_eye_height_m: f32,
    pub crouch_eye_height_m: f32,
    pub standing_height_m: f32,
    pub crouch_height_m: f32,
}

impl PlayerMovementState {
    #[must_use]
    pub fn new(spawn_pos: Vec3, agent: &AgentConfig) -> Self {
        let standing_eye = agent.standing_eye_height_m.as_f32();
        Self {
            pos: spawn_pos,
            prev_pos: spawn_pos,
            vel: Vec3::ZERO,
            grounded: true,
            crouched: false,
            crouch_t: 0.0,
            eye_height_m: standing_eye,
            prev_eye_height_m: standing_eye,
            tagging_timer_sec: 0.0,
            tagging_slow_factor: 1.0,
            collision_radius_m: agent.collision_radius_m.as_f32(),
            standing_eye_height_m: standing_eye,
            crouch_eye_height_m: agent.crouch_eye_height_m.as_f32(),
            standing_height_m: agent.standing_height_m.as_f32(),
            crouch_height_m: agent.crouch_height_m.as_f32(),
        }
    }

    pub fn reset_at(&mut self, spawn_pos: Vec3) {
        self.pos = spawn_pos;
        self.prev_pos = spawn_pos;
        self.vel = Vec3::ZERO;
        self.grounded = true;
        self.crouched = false;
        self.crouch_t = 0.0;
        self.eye_height_m = self.standing_eye_height_m;
        self.prev_eye_height_m = self.standing_eye_height_m;
        self.tagging_timer_sec = 0.0;
        self.tagging_slow_factor = 1.0;
    }

    /// Applies VALORANT bullet tagging slow (`70%` speed reduction on hit).
    pub fn apply_tag(&mut self, cfg: &MovementConfig) {
        let slow_frac = (cfg.tagging_slow_percent.as_f32() / 100.0).clamp(0.0, 0.95);
        self.tagging_slow_factor = 1.0 - slow_frac;
        self.tagging_timer_sec = cfg.tagging_duration_sec.as_f32();
    }

    #[must_use]
    pub fn horizontal_speed(&self) -> f32 {
        Vec2::new(self.vel.x, self.vel.z).length()
    }

    /// Maximum run speed for the currently equipped weapon (m/s).
    #[must_use]
    pub fn max_run_speed(&self, cfg: &MovementConfig, weapon_speed_mult: f32) -> f32 {
        cfg.knife_run_speed_mps.as_f32() * weapon_speed_mult
    }

    /// Speed threshold below which movement inaccuracy is zero (`ratio * max_run_speed`).
    #[must_use]
    pub fn deadzone_speed_for_ratio(&self, cfg: &MovementConfig, weapon_speed_mult: f32, ratio: f32) -> f32 {
        self.max_run_speed(cfg, weapon_speed_mult) * ratio
    }

    /// Default rifle/pistol deadzone threshold (`27.5%` of max run speed).
    #[must_use]
    pub fn deadzone_speed(&self, cfg: &MovementConfig, weapon_speed_mult: f32) -> f32 {
        self.deadzone_speed_for_ratio(cfg, weapon_speed_mult, cfg.deadzone_speed_ratio.as_f32())
    }

    #[must_use]
    pub fn is_in_deadzone_ratio(&self, cfg: &MovementConfig, weapon_speed_mult: f32, ratio: f32) -> bool {
        self.grounded
            && self.horizontal_speed() <= self.deadzone_speed_for_ratio(cfg, weapon_speed_mult, ratio)
    }

    #[must_use]
    pub fn is_in_deadzone(&self, cfg: &MovementConfig, weapon_speed_mult: f32) -> bool {
        self.is_in_deadzone_ratio(cfg, weapon_speed_mult, cfg.deadzone_speed_ratio.as_f32())
    }

    /// Interpolated eye position for lag-free rendering between `prev_pos` and `pos`.
    #[must_use]
    pub fn interpolated_eye_pos(&self, alpha: f32) -> Vec3 {
        let a = alpha.clamp(0.0, 1.0);
        let p = self.prev_pos.lerp(self.pos, a);
        let eye_h = self.prev_eye_height_m + (self.eye_height_m - self.prev_eye_height_m) * a;
        Vec3::new(p.x, p.y + eye_h, p.z)
    }

    /// Advances one fixed 128 Hz movement tick.
    pub fn step_tick(
        &mut self,
        dt: f32,
        input: ActionInputState,
        yaw_deg: f64,
        weapon_speed_mult: f32,
        cfg: &MovementConfig,
        world: MovementWorld<'_>,
    ) {
        let colliders = world.colliders;
        let arena_bounds = world.bounds;
        self.prev_pos = self.pos;
        self.prev_eye_height_m = self.eye_height_m;

        // Tagging timer decay
        if self.tagging_timer_sec > 0.0 {
            self.tagging_timer_sec = (self.tagging_timer_sec - dt).max(0.0);
            if self.tagging_timer_sec <= 0.0 {
                self.tagging_slow_factor = 1.0;
            }
        }

        // Smooth crouch eye-height transition (~130 ms) between 1.64 m and 1.10 m
        let allow_crouch = match world.policy {
            MovementPolicy::Locked { allow_crouch } => allow_crouch,
            _ => true,
        };
        self.crouched = allow_crouch && input.crouch_held;
        let target_crouch = if self.crouched { 1.0 } else { 0.0 };
        let crouch_rate = dt / 0.130;
        if (self.crouch_t - target_crouch).abs() <= crouch_rate {
            self.crouch_t = target_crouch;
        } else if self.crouch_t < target_crouch {
            self.crouch_t += crouch_rate;
        } else {
            self.crouch_t -= crouch_rate;
        }
        let smooth_crouch = self.crouch_t * self.crouch_t * (3.0 - 2.0 * self.crouch_t);
        self.eye_height_m = self.standing_eye_height_m
            + (self.crouch_eye_height_m - self.standing_eye_height_m) * smooth_crouch;

        if matches!(world.policy, MovementPolicy::Locked { .. }) {
            self.vel = Vec3::ZERO;
            return;
        }

        // 1:1 VALORANT Neutral SOCD + Diagonal Normalization
        let yaw_rad = (yaw_deg as f32).to_radians();
        let forward_xz = Vec2::new(yaw_rad.sin(), -yaw_rad.cos());
        let right_xz = Vec2::new(yaw_rad.cos(), yaw_rad.sin());

        let wish_x = (i8::from(input.move_right) - i8::from(input.move_left)) as f32;
        let wish_z = (i8::from(input.move_forward) - i8::from(input.move_backward)) as f32;
        let raw_wish = right_xz * wish_x + forward_xz * wish_z;
        let has_wish = raw_wish.length_squared() > 1e-6;
        let wish = if has_wish {
            raw_wish.normalize()
        } else {
            Vec2::ZERO
        };

        let max_run = self.max_run_speed(cfg, weapon_speed_mult);
        let mut target_speed = max_run;
        if self.crouched {
            target_speed *= cfg.crouch_speed_ratio_of_run.as_f32();
        } else if input.walk_held {
            target_speed *= cfg.walk_speed_ratio_of_run.as_f32();
        }
        target_speed *= self.tagging_slow_factor;

        let mut vel_xz = Vec2::new(self.vel.x, self.vel.z);
        if self.grounded {
            if !has_wish {
                // Instant crisp dead-stop on neutral input (key release or A+D Neutral SOCD).
                vel_xz = Vec2::ZERO;
            } else {
                // Immediate opposing-momentum zeroing on direction reversal (D -> A) prevents glide.
                if vel_xz.dot(wish) <= 0.0 {
                    vel_xz = Vec2::ZERO;
                }
                // Accelerate toward target speed along wish direction
                let desired = wish * target_speed;
                let delta = desired - vel_xz;
                let dist = delta.length();
                let max_step = cfg.ground_accel_per_sec.as_f32() * dt;
                if dist <= max_step {
                    vel_xz = desired;
                } else if dist > 1e-6 {
                    vel_xz += (delta / dist) * max_step;
                }
            }

            if input.jump_pressed {
                self.vel.y = cfg.jump_velocity_mps.as_f32();
                self.grounded = false;
            }
        } else {
            // Air control
            if has_wish {
                let cur_proj = vel_xz.dot(wish);
                let add = (target_speed * 0.65 - cur_proj).clamp(0.0, cfg.air_accel_mps2.as_f32() * dt);
                vel_xz += wish * add;
            }
            self.vel.y -= cfg.gravity_mps2.as_f32() * dt;
        }

        self.vel.x = vel_xz.x;
        self.vel.z = vel_xz.y;

        // Integrate position and resolve cylinder-vs-AABB cover collisions
        self.pos += self.vel * dt;
        self.resolve_collisions(colliders, arena_bounds);

        if let MovementPolicy::BoundedStrafe {
            min_x,
            max_x,
            min_z,
            max_z,
        } = world.policy
        {
            if self.pos.x <= min_x {
                self.pos.x = min_x;
                self.vel.x = self.vel.x.max(0.0);
            } else if self.pos.x >= max_x {
                self.pos.x = max_x;
                self.vel.x = self.vel.x.min(0.0);
            }
            if self.pos.z <= min_z {
                self.pos.z = min_z;
                self.vel.z = self.vel.z.max(0.0);
            } else if self.pos.z >= max_z {
                self.pos.z = max_z;
                self.vel.z = self.vel.z.min(0.0);
            }
        }
    }

    fn resolve_collisions(&mut self, colliders: &[Aabb], arena_bounds: Aabb) {
        let r = self.collision_radius_m;
        let player_h = self.standing_height_m
            + (self.crouch_height_m - self.standing_height_m) * self.crouch_t;

        // Ground plane & crate top checks
        if self.pos.y <= arena_bounds.min.y {
            self.pos.y = arena_bounds.min.y;
            if self.vel.y < 0.0 {
                self.vel.y = 0.0;
            }
            self.grounded = true;
        }

        for box_c in colliders {
            // Vertical overlap check
            if self.pos.y >= box_c.max.y - 0.02 || self.pos.y + player_h <= box_c.min.y {
                // Check landing onto top of a climbable crate
                if self.pos.x + r > box_c.min.x
                    && self.pos.x - r < box_c.max.x
                    && self.pos.z + r > box_c.min.z
                    && self.pos.z - r < box_c.max.z
                    && self.pos.y >= box_c.max.y - 0.12
                    && self.pos.y <= box_c.max.y + 0.02
                    && self.vel.y <= 0.0
                {
                    self.pos.y = box_c.max.y;
                    self.vel.y = 0.0;
                    self.grounded = true;
                }
                continue;
            }

            // Closest point on XZ AABB to player circle center
            let closest_x = self.pos.x.clamp(box_c.min.x, box_c.max.x);
            let closest_z = self.pos.z.clamp(box_c.min.z, box_c.max.z);
            let dx = self.pos.x - closest_x;
            let dz = self.pos.z - closest_z;
            let dist_sq = dx * dx + dz * dz;

            if dist_sq < r * r {
                if dist_sq > 1e-8 {
                    let dist = dist_sq.sqrt();
                    let nx = dx / dist;
                    let nz = dz / dist;
                    let push = r - dist;
                    self.pos.x += nx * push;
                    self.pos.z += nz * push;
                    let vn = self.vel.x * nx + self.vel.z * nz;
                    if vn < 0.0 {
                        self.vel.x -= vn * nx;
                        self.vel.z -= vn * nz;
                    }
                } else {
                    // Center inside AABB: push out along shallowest axis
                    let pen_left = (self.pos.x - box_c.min.x).abs();
                    let pen_right = (box_c.max.x - self.pos.x).abs();
                    let pen_back = (self.pos.z - box_c.min.z).abs();
                    let pen_front = (box_c.max.z - self.pos.z).abs();
                    let min_pen = pen_left.min(pen_right).min(pen_back).min(pen_front);
                    if (min_pen - pen_left).abs() < 1e-5 {
                        self.pos.x = box_c.min.x - r;
                        self.vel.x = self.vel.x.min(0.0);
                    } else if (min_pen - pen_right).abs() < 1e-5 {
                        self.pos.x = box_c.max.x + r;
                        self.vel.x = self.vel.x.max(0.0);
                    } else if (min_pen - pen_back).abs() < 1e-5 {
                        self.pos.z = box_c.min.z - r;
                        self.vel.z = self.vel.z.min(0.0);
                    } else {
                        self.pos.z = box_c.max.z + r;
                        self.vel.z = self.vel.z.max(0.0);
                    }
                }
            }
        }

        // Clamp inside outer arena walls
        self.pos.x = self
            .pos
            .x
            .clamp(arena_bounds.min.x + r, arena_bounds.max.x - r);
        self.pos.z = self
            .pos
            .z
            .clamp(arena_bounds.min.z + r, arena_bounds.max.z - r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameConfig;
    use crate::sim::tick::TICK_DT_F32;

    #[test]
    fn instant_stop_counter_strafe_crouch_and_karambit_speeds_match_spec() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let bounds = Aabb::new(Vec3::new(-30.0, 0.0, -60.0), Vec3::new(30.0, 10.0, 30.0));
        let world = MovementWorld {
            colliders: &[],
            bounds,
            policy: MovementPolicy::FreeArena,
        };
        let rifle_mult = cfg.weapons.rifle.run_speed_multiplier.as_f32();
        let knife_mult = cfg.weapons.karambit.run_speed_multiplier.as_f32();

        // 1. Accelerate from 0 to 5.4 m/s and verify 95% speed timing (14-17 ticks / 110-130 ms),
        //    then release A and verify 1-tick instant crisp stop (0.0 m/s & deadzone).
        let mut p_release = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let strafe_left = ActionInputState {
            move_left: true,
            ..Default::default()
        };
        let mut accel_95_ticks = 0_u32;
        for tick in 1..=64 {
            p_release.step_tick(TICK_DT_F32, strafe_left, 0.0, rifle_mult, &cfg.movement, world);
            if accel_95_ticks == 0 && p_release.horizontal_speed() >= 5.4 * 0.95 {
                accel_95_ticks = tick;
            }
        }
        let accel_95_ms = accel_95_ticks as f32 * TICK_DT_F32 * 1000.0;
        assert!(
            (14..=17).contains(&accel_95_ticks),
            "expected start accel 95% in 14..=17 ticks (110..=130 ms), got {accel_95_ticks} ticks ({accel_95_ms:.2} ms)"
        );
        assert!((p_release.horizontal_speed() - 5.4).abs() < 0.005);

        let idle = ActionInputState::default();
        p_release.step_tick(TICK_DT_F32, idle, 0.0, rifle_mult, &cfg.movement, world);
        assert_eq!(
            p_release.horizontal_speed(),
            0.0,
            "neutral release must snap horizontal velocity to 0.0 m/s in 1 tick"
        );
        assert!(p_release.is_in_deadzone(&cfg.movement, rifle_mult));

        // 2. Accelerate to full Rifle speed, then reverse (hold D) & verify immediate opposing zeroing.
        let mut p_cs = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        for _ in 0..64 {
            p_cs.step_tick(TICK_DT_F32, strafe_left, 0.0, rifle_mult, &cfg.movement, world);
        }
        assert!(p_cs.vel.x <= -5.39);
        let strafe_right = ActionInputState {
            move_right: true,
            ..Default::default()
        };
        p_cs.step_tick(TICK_DT_F32, strafe_right, 0.0, rifle_mult, &cfg.movement, world);
        assert!(
            p_cs.vel.x > 0.0,
            "opposing momentum must zero immediately on D reversal, got vel.x = {}",
            p_cs.vel.x
        );
        assert!(
            p_cs.is_in_deadzone(&cfg.movement, rifle_mult),
            "immediate reversal start step must stay inside deadzone"
        );

        // 2b. Verify smooth crouch transition (~130 ms) between 1.66 m and 1.12 m.
        let mut p_crouch = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let crouch_input = ActionInputState {
            crouch_held: true,
            ..Default::default()
        };
        let mut crouch_done_tick = 0_u32;
        for tick in 1..=32 {
            p_crouch.step_tick(TICK_DT_F32, crouch_input, 0.0, rifle_mult, &cfg.movement, world);
            if crouch_done_tick == 0 && (p_crouch.eye_height_m - 1.12).abs() < 1e-4 {
                crouch_done_tick = tick;
            }
        }
        assert!(
            (16..=18).contains(&crouch_done_tick),
            "expected crouch camera transition in ~130 ms (16-18 ticks), got {crouch_done_tick} ticks"
        );

        // 3. Neutral SOCD: holding A + D produces zero wish and snaps to 0.0 m/s in 1 tick.
        let mut p_socd = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        for _ in 0..64 {
            p_socd.step_tick(TICK_DT_F32, strafe_right, 0.0, rifle_mult, &cfg.movement, world);
        }
        let both_ad = ActionInputState {
            move_left: true,
            move_right: true,
            ..Default::default()
        };
        p_socd.step_tick(TICK_DT_F32, both_ad, 0.0, rifle_mult, &cfg.movement, world);
        assert_eq!(
            p_socd.horizontal_speed(),
            0.0,
            "A+D neutral SOCD must snap to 0.0 m/s in 1 tick"
        );

        // 4. Diagonal W + D must clamp to max_weapon_speed (never 1.414x).
        let mut p_diag = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let diag = ActionInputState {
            move_forward: true,
            move_right: true,
            ..Default::default()
        };
        for _ in 0..64 {
            p_diag.step_tick(TICK_DT_F32, diag, 0.0, rifle_mult, &cfg.movement, world);
        }
        assert!(
            (p_diag.horizontal_speed() - 5.4).abs() <= 0.001,
            "expected diagonal speed 5.400 ± 0.001 m/s, got {:.5}",
            p_diag.horizontal_speed()
        );

        // 4b. Karambit slot 3 reaches exact 6.75 m/s speed.
        let mut p_knife = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        for _ in 0..64 {
            p_knife.step_tick(TICK_DT_F32, strafe_right, 0.0, knife_mult, &cfg.movement, world);
        }
        assert!(
            (p_knife.horizontal_speed() - 6.75).abs() <= 0.005,
            "expected Karambit speed 6.75 m/s, got {:.5}",
            p_knife.horizontal_speed()
        );

        // 5. Bullet tagging slow reduces velocity and resets cleanly.
        p_cs.apply_tag(&cfg.movement);
        assert!((p_cs.tagging_slow_factor - 0.30).abs() < 1e-4);
        p_cs.reset_at(Vec3::new(1.0, 0.0, 2.0));
        assert_eq!(p_cs.horizontal_speed(), 0.0);
    }

    #[test]
    fn movement_policy_locked_prevents_all_wasd_translation_while_bounded_strafes_clamp() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let bounds = Aabb::new(Vec3::new(-20.0, 0.0, -40.0), Vec3::new(20.0, 10.0, 20.0));
        let rifle_mult = cfg.weapons.rifle.run_speed_multiplier.as_f32();
        let all_inputs = ActionInputState {
            move_forward: true,
            move_left: true,
            jump_pressed: true,
            crouch_held: true,
            ..Default::default()
        };

        let mut locked_p = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let locked_world = MovementWorld {
            colliders: &[],
            bounds,
            policy: MovementPolicy::Locked { allow_crouch: true },
        };
        for _ in 0..128 {
            locked_p.step_tick(TICK_DT_F32, all_inputs, 0.0, rifle_mult, &cfg.movement, locked_world);
        }
        assert_eq!(locked_p.pos, Vec3::ZERO);
        assert_eq!(locked_p.horizontal_speed(), 0.0);
        assert!(locked_p.crouched);

        let mut bounded_p = PlayerMovementState::new(Vec3::ZERO, &cfg.agent);
        let bounded_world = MovementWorld {
            colliders: &[],
            bounds,
            policy: MovementPolicy::BoundedStrafe {
                min_x: -2.0,
                max_x: 2.0,
                min_z: -1.0,
                max_z: 1.0,
            },
        };
        let strafe_left = ActionInputState {
            move_left: true,
            ..Default::default()
        };
        for _ in 0..256 {
            bounded_p.step_tick(TICK_DT_F32, strafe_left, 0.0, rifle_mult, &cfg.movement, bounded_world);
        }
        assert!((bounded_p.pos.x - (-2.0)).abs() < 1e-4);
    }
}
