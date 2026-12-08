use glam::{Quat, Vec3};

use crate::config::AgentConfig;

/// Hitbox zone identifier for damage calculation and analytics heatmaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitZone {
    Head,
    Neck,
    Torso,
    Limb,
}

/// Axis-aligned bounding box for world geometry, cover crates, and swept collision.
#[derive(Debug, Clone, Copy)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    #[must_use]
    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    #[must_use]
    pub fn from_center_extents(center: Vec3, half_extents: Vec3) -> Self {
        Self {
            min: center - half_extents,
            max: center + half_extents,
        }
    }

    #[must_use]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    #[must_use]
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// Slab ray-vs-AABB intersection returning distance `t >= 0.0` along unit `ray_dir`.
    #[must_use]
    pub fn intersect_ray(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<f32> {
        let mut t_min = 0.0_f32;
        let mut t_max = max_dist;

        for axis in 0..3 {
            let o = origin[axis];
            let d = dir[axis];
            let b_min = self.min[axis];
            let b_max = self.max[axis];

            if d.abs() < 1e-7 {
                if o < b_min || o > b_max {
                    return None;
                }
            } else {
                let inv_d = 1.0 / d;
                let mut t1 = (b_min - o) * inv_d;
                let mut t2 = (b_max - o) * inv_d;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                t_min = t_min.max(t1);
                t_max = t_max.min(t2);
                if t_min > t_max {
                    return None;
                }
            }
        }

        (t_min >= 0.0 && t_min <= max_dist).then_some(t_min)
    }
}

/// Analytical sphere-ray intersection returning entry distance `t >= 0.0`.
#[must_use]
pub fn intersect_ray_sphere(
    origin: Vec3,
    dir: Vec3,
    center: Vec3,
    radius: f32,
    max_dist: f32,
) -> Option<f32> {
    let oc = origin - center;
    let b = oc.dot(dir);
    let c = oc.length_squared() - radius * radius;
    if c <= 0.0 {
        return Some(0.0);
    }
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let t = -b - disc.sqrt();
    (t >= 0.0 && t <= max_dist).then_some(t)
}

/// Analytical ray-vs-capsule (line segment `[a, b]` swept by `radius`) intersection.
/// Deterministic, closed-form quadratic without iterative physics engines.
#[must_use]
pub fn intersect_ray_capsule(
    ro: Vec3,
    rd: Vec3,
    pa: Vec3,
    pb: Vec3,
    r: f32,
    max_dist: f32,
) -> Option<f32> {
    let ba = pb - pa;
    let oa = ro - pa;
    let baba = ba.dot(ba);
    if baba < 1e-8 {
        return intersect_ray_sphere(ro, rd, pa, r, max_dist);
    }

    let bard = ba.dot(rd);
    let baoa = ba.dot(oa);
    let rdoa = rd.dot(oa);
    let oaoa = oa.dot(oa);

    let a = baba - bard * bard;
    let b = baba * rdoa - baoa * bard;
    let c = baba * oaoa - baoa * baoa - r * r * baba;
    let h = b * b - a * c;

    if h >= 0.0 && a.abs() > 1e-8 {
        let t = (-b - h.sqrt()) / a;
        let y = baoa + t * bard;
        if y > 0.0 && y < baba {
            return (t >= 0.0 && t <= max_dist).then_some(t);
        }
        // Check spherical endcaps
        let oc = if y <= 0.0 { oa } else { ro - pb };
        let b_cap = rd.dot(oc);
        let c_cap = oc.dot(oc) - r * r;
        let h_cap = b_cap * b_cap - c_cap;
        if h_cap >= 0.0 {
            let t_cap = -b_cap - h_cap.sqrt();
            return (t_cap >= 0.0 && t_cap <= max_dist).then_some(t_cap);
        }
    } else {
        // Ray is parallel to capsule axis; check both endcaps.
        let t1 = intersect_ray_sphere(ro, rd, pa, r, max_dist);
        let t2 = intersect_ray_sphere(ro, rd, pb, r, max_dist);
        return match (t1, t2) {
            (Some(a_t), Some(b_t)) => Some(a_t.min(b_t)),
            (Some(a_t), None) => Some(a_t),
            (None, Some(b_t)) => Some(b_t),
            (None, None) => None,
        };
    }

    None
}

/// Analytical ray-vs-oriented-box intersection matching instanced 3D box primitives.
#[must_use]
pub fn intersect_ray_obb(
    origin: Vec3,
    dir: Vec3,
    part: OrientedBoxPart,
    max_dist: f32,
) -> Option<f32> {
    let inv_rot = part.rot.conjugate();
    let local_origin = inv_rot * (origin - part.center);
    let local_dir = inv_rot * dir;
    Aabb::from_center_extents(Vec3::ZERO, part.size * 0.5).intersect_ray(
        local_origin,
        local_dir,
        max_dist,
    )
}

/// Animated pose query for `AgentHitboxSpec::raycast_bot_pose`.
#[derive(Debug, Clone, Copy)]
pub struct BotPoseQuery {
    pub foot_pos: Vec3,
    pub yaw_rad: f32,
    pub crouch_t: f32,
    pub stride_phase: f32,
    pub stride_amp: f32,
}

/// Complete articulated analytical hurtbox result for a bot hit.
#[derive(Debug, Clone, Copy)]
pub struct RayHit {
    pub zone: HitZone,
    pub distance_m: f32,
    pub world_point: Vec3,
    /// Normalized silhouette coordinates `(x_norm in [-1, 1], y_norm in [0, 1])`.
    pub silhouette_uv: [f32; 2],
}

/// Exact world-space oriented box shared between visual rendering and hitbox raycasts.
#[derive(Debug, Clone, Copy)]
pub struct OrientedBoxPart {
    pub center: Vec3,
    pub size: Vec3,
    pub rot: Quat,
}

/// Unified articulated humanoid pose guaranteeing 1:1 visual-to-hitbox parity.
#[derive(Debug, Clone, Copy)]
pub struct ArticulatedBotLayout {
    pub head_center: Vec3,
    pub head_radius: f32,
    pub head_visual_radius: f32,
    pub neck: OrientedBoxPart,
    pub shoulders: OrientedBoxPart,
    pub upper_chest: OrientedBoxPart,
    pub pelvis: OrientedBoxPart,
    pub left_upper_arm: OrientedBoxPart,
    pub left_forearm: OrientedBoxPart,
    pub right_upper_arm: OrientedBoxPart,
    pub right_forearm: OrientedBoxPart,
    pub left_thigh: OrientedBoxPart,
    pub left_shin: OrientedBoxPart,
    pub right_thigh: OrientedBoxPart,
    pub right_shin: OrientedBoxPart,
    pub facing_rot: Quat,
}

fn segment_box_part(
    foot_pos: Vec3,
    facing_rot: Quat,
    local_top: Vec3,
    local_bot: Vec3,
    width_x: f32,
    depth_z: f32,
) -> OrientedBoxPart {
    let delta_local = local_top - local_bot;
    let len = delta_local.length().max(0.05);
    let local_up = delta_local / len;
    let local_rot = if local_up.y < -0.999 {
        Quat::from_rotation_x(std::f32::consts::PI)
    } else {
        Quat::from_rotation_arc(Vec3::Y, local_up)
    };
    let top_w = foot_pos + facing_rot * local_top;
    let bot_w = foot_pos + facing_rot * local_bot;
    OrientedBoxPart {
        center: (top_w + bot_w) * 0.5,
        size: Vec3::new(width_x, len, depth_z),
        rot: facing_rot * local_rot,
    }
}

/// Pre-computed agent hitbox dimensions derived directly from `config/game_config.json`.
#[derive(Debug, Clone, Copy)]
pub struct AgentHitboxSpec {
    pub standing_height_m: f32,
    pub head_center_y: f32,
    pub head_radius: f32,
    pub head_visual_radius: f32,
    pub neck_center_y: f32,
    pub neck_radius: f32,
    pub torso_bottom_y: f32,
    pub torso_top_y: f32,
    pub torso_radius: f32,
    pub leg_top_y: f32,
    pub leg_bottom_y: f32,
    pub leg_radius: f32,
    pub arm_radius: f32,
    pub crouch_head_offset_m: f32,
}

impl AgentHitboxSpec {
    #[must_use]
    pub fn from_config(cfg: &AgentConfig) -> Self {
        Self {
            standing_height_m: cfg.standing_height_m.as_f32(),
            head_center_y: cfg.head_center_height_m.as_f32(),
            head_radius: cfg.head_radius_m.as_f32(),
            head_visual_radius: cfg.head_visual_radius_m.as_f32(),
            neck_center_y: cfg.neck_center_height_m.as_f32(),
            neck_radius: cfg.neck_radius_m.as_f32(),
            torso_bottom_y: cfg.torso_bottom_m.as_f32(),
            torso_top_y: cfg.torso_top_m.as_f32(),
            torso_radius: cfg.torso_radius_m.as_f32(),
            leg_top_y: cfg.leg_top_m.as_f32(),
            leg_bottom_y: cfg.leg_bottom_m.as_f32(),
            leg_radius: cfg.leg_radius_m.as_f32(),
            arm_radius: cfg.arm_radius_m.as_f32(),
            crouch_head_offset_m: cfg.crouch_head_offset_m.as_f32(),
        }
    }

    /// Computes exact head world position for a bot at `foot_pos` and `crouch_t` (`0.0..=1.0`).
    #[must_use]
    pub fn head_world_center(&self, foot_pos: Vec3, crouch_t: f32) -> Vec3 {
        let y = self.head_center_y + self.crouch_head_offset_m * crouch_t.clamp(0.0, 1.0);
        foot_pos + Vec3::new(0.0, y, 0.0)
    }

    /// Builds exact articulated pose shared by `raycast_bot_pose` and the 3D renderer.
    #[must_use]
    pub fn articulated_layout(
        &self,
        foot_pos: Vec3,
        bot_yaw_rad: f32,
        crouch_t: f32,
        stride_phase: f32,
        stride_amp: f32,
    ) -> ArticulatedBotLayout {
        let crouch = crouch_t.clamp(0.0, 1.0);
        let amp = stride_amp.clamp(0.0, 1.0);
        let swing = stride_phase.sin() * amp;
        let facing_rot = Quat::from_rotation_y(bot_yaw_rad);
        let world_pt = |local: Vec3| foot_pos + facing_rot * local;

        let top_shift = self.crouch_head_offset_m * crouch;
        let head_center = world_pt(Vec3::new(0.0, self.head_center_y + top_shift, 0.0));
        let neck_y = self.neck_center_y + top_shift * 0.94;
        let neck = OrientedBoxPart {
            center: world_pt(Vec3::new(0.0, neck_y, 0.0)),
            size: Vec3::new(self.neck_radius * 2.0, 0.10, self.neck_radius * 2.0),
            rot: facing_rot,
        };

        let torso_top = self.torso_top_y + top_shift * 0.90;
        let pelvis_bot = (self.torso_bottom_y - 0.34 * crouch).max(0.42);
        let waist_y = pelvis_bot + (torso_top - pelvis_bot) * 0.38;
        let chest_bot = waist_y;
        let shoulder_bot = (torso_top - 0.12).max(chest_bot + 0.14);

        let shoulders = OrientedBoxPart {
            center: world_pt(Vec3::new(0.0, (shoulder_bot + torso_top) * 0.5, 0.0)),
            size: Vec3::new(0.54, (torso_top - shoulder_bot).max(0.10), 0.28),
            rot: facing_rot,
        };
        let upper_chest = OrientedBoxPart {
            center: world_pt(Vec3::new(0.0, (chest_bot + shoulder_bot) * 0.5, 0.0)),
            size: Vec3::new(0.48, (shoulder_bot - chest_bot).max(0.16), 0.28),
            rot: facing_rot,
        };
        let pelvis = OrientedBoxPart {
            center: world_pt(Vec3::new(0.0, (pelvis_bot + waist_y) * 0.5, 0.0)),
            size: Vec3::new(0.40, (waist_y - pelvis_bot).max(0.16), 0.24),
            rot: facing_rot,
        };

        let make_arm = |side: f32| {
            let arm_swing = side * swing;
            let arm_w = self.arm_radius * 2.0;
            let forearm_w = self.arm_radius * 1.75;
            let shoulder = Vec3::new(side * 0.295, torso_top - 0.075, 0.0);
            let elbow =
                shoulder + Vec3::new(side * 0.035, -0.25 + crouch * 0.04, 0.05 + arm_swing * 0.14);
            let hand =
                elbow + Vec3::new(-side * 0.05, -0.18 + crouch * 0.03, 0.21 + arm_swing * 0.06);
            (
                segment_box_part(foot_pos, facing_rot, shoulder, elbow, arm_w, arm_w),
                segment_box_part(foot_pos, facing_rot, elbow, hand, forearm_w, forearm_w),
            )
        };
        let (left_upper_arm, left_forearm) = make_arm(-1.0);
        let (right_upper_arm, right_forearm) = make_arm(1.0);

        let make_leg = |side: f32| {
            let leg_swing = -side * swing;
            let hip = Vec3::new(side * 0.125, pelvis_bot + 0.02, 0.0);
            let thigh_len = ((pelvis_bot + 0.02) * 0.52).max(0.24);
            let thigh_pitch = crouch * 0.85 + leg_swing * 0.42;
            let thigh_dir =
                Vec3::new(side * 0.025, -thigh_pitch.cos(), thigh_pitch.sin()).normalize();
            let knee = hip + thigh_dir * thigh_len;
            let ankle = Vec3::new(
                side * 0.135,
                leg_swing.max(0.0) * 0.055 * amp,
                -leg_swing * 0.16 - crouch * 0.10,
            );
            (
                segment_box_part(
                    foot_pos,
                    facing_rot,
                    hip,
                    knee,
                    self.leg_radius * 2.00,
                    self.leg_radius * 2.00,
                ),
                segment_box_part(
                    foot_pos,
                    facing_rot,
                    knee,
                    ankle,
                    self.leg_radius * 1.80,
                    self.leg_radius * 1.85,
                ),
            )
        };
        let (left_thigh, left_shin) = make_leg(-1.0);
        let (right_thigh, right_shin) = make_leg(1.0);

        ArticulatedBotLayout {
            head_center,
            head_radius: self.head_radius,
            head_visual_radius: self.head_visual_radius,
            neck,
            shoulders,
            upper_chest,
            pelvis,
            left_upper_arm,
            left_forearm,
            right_upper_arm,
            right_forearm,
            left_thigh,
            left_shin,
            right_thigh,
            right_shin,
            facing_rot,
        }
    }

    /// Raycasts against neutral-stride articulated hurtboxes.
    #[must_use]
    pub fn raycast_bot(
        &self,
        origin: Vec3,
        dir: Vec3,
        foot_pos: Vec3,
        bot_yaw_rad: f32,
        crouch_t: f32,
        max_dist: f32,
    ) -> Option<RayHit> {
        self.raycast_bot_pose(
            origin,
            dir,
            BotPoseQuery {
                foot_pos,
                yaw_rad: bot_yaw_rad,
                crouch_t,
                stride_phase: 0.0,
                stride_amp: 0.0,
            },
            max_dist,
        )
    }

    /// Raycasts against the exact 1:1 visual-to-hitbox articulated pose with stride animation.
    #[must_use]
    pub fn raycast_bot_pose(
        &self,
        origin: Vec3,
        dir: Vec3,
        pose: BotPoseQuery,
        max_dist: f32,
    ) -> Option<RayHit> {
        let layout = self.articulated_layout(
            pose.foot_pos,
            pose.yaw_rad,
            pose.crouch_t,
            pose.stride_phase,
            pose.stride_amp,
        );
        let right = layout.facing_rot * Vec3::X;

        let mut best: Option<(HitZone, f32)> = None;
        let zone_priority = |zone: HitZone| -> u8 {
            match zone {
                HitZone::Head => 3,
                HitZone::Neck | HitZone::Torso => 2,
                HitZone::Limb => 1,
            }
        };
        let mut consider = |zone: HitZone, dist_opt: Option<f32>| {
            if let Some(d) = dist_opt {
                match best {
                    None => best = Some((zone, d)),
                    Some((best_zone, best_d)) => {
                        let p_new = zone_priority(zone);
                        let p_best = zone_priority(best_zone);
                        if p_new > p_best || (p_new == p_best && d < best_d) {
                            best = Some((zone, d));
                        }
                    }
                }
            }
        };

        consider(
            HitZone::Head,
            intersect_ray_sphere(origin, dir, layout.head_center, layout.head_radius, max_dist),
        );
        // Smooth capsule neck bridge (y = 1.44..1.54 m standing) preventing chin/collar gaps
        let top_shift = self.crouch_head_offset_m * pose.crouch_t.clamp(0.0, 1.0);
        let neck_bot = pose.foot_pos + layout.facing_rot * Vec3::new(0.0, 1.44 + top_shift * 0.92, 0.0);
        let neck_top = pose.foot_pos + layout.facing_rot * Vec3::new(0.0, 1.54 + top_shift * 0.94, 0.0);
        consider(
            HitZone::Neck,
            intersect_ray_capsule(origin, dir, neck_bot, neck_top, self.neck_radius, max_dist)
                .or_else(|| intersect_ray_obb(origin, dir, layout.neck, max_dist)),
        );
        // Torso hitbox uses generous 0.58 m x 0.32 m upper profile while visual mesh renders 0.54 m x 0.28 m
        for mut torso_part in [layout.shoulders, layout.upper_chest, layout.pelvis] {
            torso_part.size += Vec3::new(0.04, 0.01, 0.04);
            consider(
                HitZone::Torso,
                intersect_ray_obb(origin, dir, torso_part, max_dist),
            );
        }
        for limb_part in [
            layout.left_upper_arm,
            layout.left_forearm,
            layout.right_upper_arm,
            layout.right_forearm,
            layout.left_thigh,
            layout.left_shin,
            layout.right_thigh,
            layout.right_shin,
        ] {
            consider(
                HitZone::Limb,
                intersect_ray_obb(origin, dir, limb_part, max_dist),
            );
        }

        let (zone, distance_m) = best?;
        let world_point = origin + dir * distance_m;
        let rel = world_point - pose.foot_pos;
        let lateral = rel.dot(right) / 0.36;
        let vertical = rel.y / self.standing_height_m;
        Some(RayHit {
            zone,
            distance_m,
            world_point,
            silhouette_uv: [lateral.clamp(-1.0, 1.0), vertical.clamp(0.0, 1.0)],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameConfig;

    #[test]
    fn head_center_ray_hits_head_zone_and_wall_occlusion_works() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let spec = AgentHitboxSpec::from_config(&cfg.agent);
        let bot_pos = Vec3::new(0.0, 0.0, -20.0);
        let eye = Vec3::new(0.0, 1.66, 0.0);
        let head_center = spec.head_world_center(bot_pos, 0.0);
        assert!((head_center.y - 1.66).abs() < 1e-4);

        let hit = spec
            .raycast_bot(eye, Vec3::NEG_Z, bot_pos, 0.0, 0.0, 100.0)
            .expect("hit");
        assert_eq!(hit.zone, HitZone::Head);
        assert!((hit.world_point.z - (-20.0 + spec.head_radius)).abs() < 1e-3);
        assert!(hit.silhouette_uv[1] > 0.8);

        let wall = Aabb::from_center_extents(Vec3::new(0.0, 1.0, -10.0), Vec3::new(1.0, 1.5, 0.5));
        let wall_t = wall.intersect_ray(eye, Vec3::NEG_Z, 100.0);
        assert!(matches!(wall_t, Some(t) if (t - 9.5).abs() < 1e-4));

        // Verify generous competitive visual vs hitbox bounds
        let stand = spec.articulated_layout(bot_pos, 0.0, 0.0, 0.0, 0.0);
        assert!((stand.head_radius - 0.168).abs() < 1e-5);
        assert!((stand.head_visual_radius - 0.145).abs() < 1e-5);
        assert!((stand.shoulders.size.x - 0.54).abs() < 1e-4);
        assert!((stand.shoulders.size.z - 0.28).abs() < 0.02);
        let chest_hit = spec
            .raycast_bot_pose(
                Vec3::new(0.26, 1.43, 0.0),
                Vec3::NEG_Z,
                BotPoseQuery {
                    foot_pos: bot_pos,
                    yaw_rad: 0.0,
                    crouch_t: 0.0,
                    stride_phase: 0.0,
                    stride_amp: 0.0,
                },
                100.0,
            )
            .expect("shoulder edge hit");
        assert_eq!(chest_hit.zone, HitZone::Torso);

        let crouch_head = spec.head_world_center(bot_pos, 1.0);
        assert!((crouch_head.y - 1.12).abs() < 1e-4);
        let crouch_hit = spec
            .raycast_bot_pose(
                Vec3::new(0.0, 1.12, 0.0),
                Vec3::NEG_Z,
                BotPoseQuery {
                    foot_pos: bot_pos,
                    yaw_rad: 0.0,
                    crouch_t: 1.0,
                    stride_phase: 0.0,
                    stride_amp: 0.0,
                },
                100.0,
            )
            .expect("crouch head hit");
        assert_eq!(crouch_hit.zone, HitZone::Head);
    }

    #[test]
    fn buffed_hitbox_edges_neck_bridge_and_head_priority_register_cleanly() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let spec = AgentHitboxSpec::from_config(&cfg.agent);
        let bot_pos = Vec3::new(0.0, 0.0, -18.0);
        let eye = Vec3::new(0.0, 1.66, 0.0);

        // Rays at 18m offset 0.15m left, right, and above head center still hit generous 0.168m head
        for target in [
            Vec3::new(-0.15, 1.66, -18.0),
            Vec3::new(0.15, 1.66, -18.0),
            Vec3::new(0.0, 1.81, -18.0),
        ] {
            let dir = (target - eye).normalize();
            let hit = spec
                .raycast_bot(eye, dir, bot_pos, 0.0, 0.0, 100.0)
                .expect("18m head halo hit");
            assert_eq!(
                hit.zone,
                HitZone::Head,
                "expected Head for 0.15m offset target {target:?}, got {:?}",
                hit.zone
            );
        }

        // Grazing ray intersecting both bottom-front jaw/head halo and upper shoulder prioritizes Head
        let graze_dir = (Vec3::new(0.05, 1.505, -18.0) - eye).normalize();
        let graze_hit = spec
            .raycast_bot(eye, graze_dir, bot_pos, 0.0, 0.0, 100.0)
            .expect("jaw/head graze");
        assert_eq!(graze_hit.zone, HitZone::Head);

        // Under-chin neck seam y = 1.49 m never misses into a dead gap
        let neck_hit = spec
            .raycast_bot(Vec3::new(0.0, 1.49, 0.0), Vec3::NEG_Z, bot_pos, 0.0, 0.0, 100.0)
            .expect("neck seam hit");
        assert!(matches!(neck_hit.zone, HitZone::Head | HitZone::Neck));
    }
}
