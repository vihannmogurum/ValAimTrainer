pub mod bot_ai;
pub mod hitbox;
pub mod movement;
pub mod scenarios;
pub mod tick;
pub mod weapons;

use glam::Vec3;

use crate::sim::hitbox::Aabb;

/// Architectural block in the 1:1 metric arena with material color & head-level trim flag.
#[derive(Debug, Clone, Copy)]
pub struct WorldBlock {
    pub bounds: Aabb,
    pub color: [f32; 3],
    pub show_head_trim: bool,
}

/// Range target bot state (interpolated between `prev_pos` and `pos` for rendering).
#[derive(Debug, Clone, Copy)]
pub struct RangeTarget {
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub yaw_rad: f32,
    pub crouch_t: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub respawn_timer_sec: f32,
    pub base_x: f32,
    pub strafe_amp: f32,
    pub strafe_speed: f32,
    pub phase: f32,
}

impl RangeTarget {
    #[must_use]
    pub fn interpolated_pos(&self, alpha: f32) -> Vec3 {
        self.prev_pos.lerp(self.pos, alpha.clamp(0.0, 1.0))
    }

    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.hp > 0.0
    }
}

/// Static metric Ascent/Range-inspired arena geometry (`1.0 unit = 1.0 meter`).
#[derive(Debug, Clone)]
pub struct ArenaWorld {
    pub player_bounds: Aabb,
    pub player_spawn: Vec3,
    pub blocks: Vec<WorldBlock>,
    pub colliders: Vec<Aabb>,
}

impl ArenaWorld {
    #[must_use]
    pub fn build_range_arena() -> Self {
        let player_bounds = Aabb::new(Vec3::new(-16.0, 0.0, -45.0), Vec3::new(16.0, 12.0, 8.0));
        let player_spawn = Vec3::new(0.0, 0.0, 0.0);

        let mut blocks = Vec::with_capacity(24);
        let wall_col = [0.24, 0.27, 0.31];
        let crate_col = [0.36, 0.33, 0.28];
        let metal_col = [0.18, 0.22, 0.27];

        // Left, Right, Back, and Far End perimeter walls (with head-level trim at 1.64m)
        blocks.push(WorldBlock {
            bounds: Aabb::new(Vec3::new(-17.0, 0.0, -46.0), Vec3::new(-16.0, 6.0, 9.0)),
            color: wall_col,
            show_head_trim: true,
        });
        blocks.push(WorldBlock {
            bounds: Aabb::new(Vec3::new(16.0, 0.0, -46.0), Vec3::new(17.0, 6.0, 9.0)),
            color: wall_col,
            show_head_trim: true,
        });
        blocks.push(WorldBlock {
            bounds: Aabb::new(Vec3::new(-16.0, 0.0, 8.0), Vec3::new(16.0, 6.0, 9.0)),
            color: wall_col,
            show_head_trim: true,
        });
        blocks.push(WorldBlock {
            bounds: Aabb::new(Vec3::new(-16.0, 0.0, -46.0), Vec3::new(16.0, 6.0, -45.0)),
            color: wall_col,
            show_head_trim: true,
        });

        // Ascent-style center pillar / double-stack cover at 12m & 22m
        blocks.push(WorldBlock {
            bounds: Aabb::from_center_extents(Vec3::new(-3.2, 1.1, -12.0), Vec3::new(0.85, 1.1, 0.85)),
            color: crate_col,
            show_head_trim: true,
        });
        blocks.push(WorldBlock {
            bounds: Aabb::from_center_extents(Vec3::new(4.0, 0.72, -16.0), Vec3::new(0.85, 0.72, 0.85)),
            color: metal_col,
            show_head_trim: false,
        });
        blocks.push(WorldBlock {
            bounds: Aabb::from_center_extents(Vec3::new(-5.8, 1.5, -24.0), Vec3::new(1.2, 1.5, 0.55)),
            color: wall_col,
            show_head_trim: true,
        });
        blocks.push(WorldBlock {
            bounds: Aabb::from_center_extents(Vec3::new(6.2, 1.5, -28.0), Vec3::new(1.2, 1.5, 0.55)),
            color: wall_col,
            show_head_trim: true,
        });

        let colliders = blocks.iter().map(|b| b.bounds).collect();
        Self {
            player_bounds,
            player_spawn,
            blocks,
            colliders,
        }
    }
}
