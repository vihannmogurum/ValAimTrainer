use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use egui_wgpu::RendererOptions;
use glam::{Mat4, Quat, Vec3};
use thiserror::Error;
use wgpu::util::DeviceExt;
use winit::dpi::PhysicalSize;
use winit::window::Window;

use crate::sim::bot_ai::BotRenderSnapshot;
use crate::sim::hitbox::{AgentHitboxSpec, BotPoseQuery};
use crate::sim::weapons::{ViewmodelPose, WeaponId};
use crate::sim::{ArenaWorld, RangeTarget};

pub const MAX_INSTANCES: usize = 1024;
pub const MAX_VM_INSTANCES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsaaMode {
    Off,
    X2,
    X4,
}

impl MsaaMode {
    #[must_use]
    pub const fn sample_count(self) -> u32 {
        match self {
            Self::Off => 1,
            Self::X2 => 2,
            Self::X4 => 4,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off (1x)",
            Self::X2 => "2x MSAA",
            Self::X4 => "4x MSAA",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderScale {
    P75,
    P85,
    P100,
}

impl RenderScale {
    #[must_use]
    pub const fn factor(self) -> f32 {
        match self {
            Self::P75 => 0.75,
            Self::P85 => 0.85,
            Self::P100 => 1.00,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::P75 => "75%",
            Self::P85 => "85%",
            Self::P100 => "100%",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadowMode {
    Off,
    Simple,
}

impl ShadowMode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Simple => "Simple",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnemyHighlightColor {
    Red,
    Purple,
    Yellow,
}

impl EnemyHighlightColor {
    #[must_use]
    pub const fn rgb(self) -> [f32; 4] {
        match self {
            Self::Red => [1.0, 0.19, 0.22, 1.0],
            Self::Purple => [0.80, 0.30, 1.0, 1.0],
            Self::Yellow => [1.0, 0.90, 0.20, 1.0],
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Purple => "Purple",
            Self::Yellow => "Yellow",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentModeSetting {
    Immediate,
    Mailbox,
    Fifo,
}

impl PresentModeSetting {
    #[must_use]
    pub const fn to_wgpu(self) -> wgpu::PresentMode {
        match self {
            Self::Immediate => wgpu::PresentMode::Immediate,
            Self::Mailbox => wgpu::PresentMode::Mailbox,
            Self::Fifo => wgpu::PresentMode::Fifo,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Immediate => "Immediate (Uncapped)",
            Self::Mailbox => "Mailbox (Low-Lat)",
            Self::Fifo => "Fifo (VSync)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphicsSettings {
    pub present_mode: PresentModeSetting,
    pub msaa: MsaaMode,
    pub render_scale: RenderScale,
    pub shadows: ShadowMode,
    pub enemy_highlight: EnemyHighlightColor,
    pub show_viewmodel: bool,
    pub left_handed_viewmodel: bool,
    pub show_velocity_pill: bool,
    pub camera_shake_enabled: bool,
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            present_mode: PresentModeSetting::Mailbox,
            msaa: MsaaMode::Off,
            render_scale: RenderScale::P100,
            shadows: ShadowMode::Simple,
            enemy_highlight: EnemyHighlightColor::Purple,
            show_viewmodel: true,
            left_handed_viewmodel: false,
            show_velocity_pill: true,
            camera_shake_enabled: true,
        }
    }
}

/// Camera-local `~68°` horizontal-FOV projection matrix dedicated to the FPP weapon pass.
#[must_use]
pub fn viewmodel_projection_matrix(viewport_aspect: f32) -> Mat4 {
    let aspect = viewport_aspect.max(0.25);
    let half_hfov_rad = (68.0_f32 * 0.5).to_radians();
    let vfov_rad = 2.0 * (half_hfov_rad.tan() / aspect).atan();
    glam::camera::rh::proj::directx::perspective(vfov_rad, aspect, 0.03, 5.0)
}

/// Errors that can occur while initializing or rendering with `wgpu`.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("failed to create wgpu surface: {0}")]
    CreateSurface(#[from] wgpu::CreateSurfaceError),

    #[error("failed to find a compatible GPU adapter: {0}")]
    RequestAdapter(#[from] wgpu::RequestAdapterError),

    #[error("failed to open GPU device: {0}")]
    RequestDevice(#[from] wgpu::RequestDeviceError),

    #[error("wgpu surface returned no supported texture formats")]
    NoSurfaceFormat,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct InstanceRaw {
    model: [[f32; 4]; 4],
    color_and_flags: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SceneUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    highlight_color: [f32; 4],
    sun_dir_and_shadows: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
struct MeshSlice {
    index_offset: u32,
    index_count: u32,
    base_vertex: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct TracerVisual {
    pub start: Vec3,
    pub end: Vec3,
    pub life_sec: f32,
    pub is_headshot: bool,
}

struct OffscreenTargets {
    width: u32,
    height: u32,
    msaa_samples: u32,
    color_view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,
    depth_view: wgpu::TextureView,
    blit_bind_group: wgpu::BindGroup,
}

/// All per-frame inputs required to render the 3D scene and `egui` overlay.
pub struct RenderFrameParams<'a> {
    pub view_proj: Mat4,
    pub viewmodel_proj: Mat4,
    pub camera_pos: Vec3,
    pub batch: &'a SceneBatch,
    pub paint_jobs: &'a [egui::ClippedPrimitive],
    pub textures_delta: &'a mut egui::TexturesDelta,
    pub pixels_per_point: f32,
}
/// Pre-allocated scene instance collector (zero allocations during frame rendering).
pub struct SceneBatch {
    pub box_instances: Vec<InstanceRaw>,
    pub sphere_instances: Vec<InstanceRaw>,
    pub vm_box_instances: Vec<InstanceRaw>,
    pub vm_cyl_instances: Vec<InstanceRaw>,
    pub vm_karambit_instances: Vec<InstanceRaw>,
}

impl Default for SceneBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneBatch {
    #[must_use]
    pub fn new() -> Self {
        Self {
            box_instances: Vec::with_capacity(MAX_INSTANCES),
            sphere_instances: Vec::with_capacity(MAX_INSTANCES),
            vm_box_instances: Vec::with_capacity(MAX_VM_INSTANCES),
            vm_cyl_instances: Vec::with_capacity(MAX_VM_INSTANCES),
            vm_karambit_instances: Vec::with_capacity(4),
        }
    }

    pub fn clear(&mut self) {
        self.box_instances.clear();
        self.sphere_instances.clear();
        self.vm_box_instances.clear();
        self.vm_cyl_instances.clear();
        self.vm_karambit_instances.clear();
    }

    pub fn push_box(&mut self, center: Vec3, size: Vec3, rot: Quat, color: [f32; 3], flags: u32) {
        if self.box_instances.len() >= MAX_INSTANCES {
            return;
        }
        let model = Mat4::from_scale_rotation_translation(size, rot, center);
        self.box_instances.push(InstanceRaw {
            model: model.to_cols_array_2d(),
            color_and_flags: [color[0], color[1], color[2], flags as f32],
        });
    }

    pub fn push_sphere(&mut self, center: Vec3, scale: Vec3, color: [f32; 3], flags: u32) {
        if self.sphere_instances.len() >= MAX_INSTANCES {
            return;
        }
        let model = Mat4::from_scale_rotation_translation(scale, Quat::IDENTITY, center);
        self.sphere_instances.push(InstanceRaw {
            model: model.to_cols_array_2d(),
            color_and_flags: [color[0], color[1], color[2], flags as f32],
        });
    }

    /// Populates the camera-local FPP gun / Reaver Karambit viewmodel + brief muzzle flash with zero heap allocations.
    pub fn populate_viewmodel(&mut self, pose: ViewmodelPose, show: bool, left_handed: bool) {
        self.vm_box_instances.clear();
        self.vm_cyl_instances.clear();
        self.vm_karambit_instances.clear();
        if !show || pose.hidden {
            return;
        }

        let hand_sign = if left_handed { -1.0_f32 } else { 1.0_f32 };

        if pose.weapon == WeaponId::Karambit {
            let pull_t = pose.karambit_pullout_t.clamp(0.0, 1.0);
            let slash_t = pose.karambit_slash_t.clamp(0.0, 1.0);

            // Stage 1: rise from bottom-right; Stage 2: 360-deg finger ring spin around [0,0,0]; Stage 3: lock
            let rise_y = if pull_t < 0.28 {
                let k = pull_t / 0.28;
                let s = k * k * (3.0 - 2.0 * k);
                -0.16 * (1.0 - s)
            } else {
                0.0
            };
            let spin_rad = if pull_t < 0.20 {
                0.0
            } else if pull_t < 0.80 {
                let k = (pull_t - 0.20) / 0.60;
                let s = k * k * (3.0 - 2.0 * k);
                std::f32::consts::TAU * s
            } else {
                0.0
            };
            let lock_tilt = if pull_t >= 0.78 {
                let k = ((pull_t - 0.78) / 0.22).clamp(0.0, 1.0);
                (k * std::f32::consts::PI).sin() * 0.10
            } else {
                0.0
            };

            // Crisp diagonal melee slash arc
            let slash_arc = if slash_t > 0.0 {
                if slash_t < 0.42 {
                    let k = slash_t / 0.42;
                    k * k * (3.0 - 2.0 * k)
                } else {
                    let k = (slash_t - 0.42) / 0.58;
                    1.0 - (k * k * (3.0 - 2.0 * k))
                }
            } else {
                0.0
            };

            let pos = Vec3::new(
                (0.175 - 0.16 * slash_arc) * hand_sign + pose.sway_x,
                -0.165 + rise_y + 0.045 * slash_arc + pose.sway_y,
                -0.31 - 0.095 * slash_arc,
            );
            let rot = Quat::from_rotation_y((0.46 - 1.15 * slash_arc) * hand_sign)
                * Quat::from_rotation_z((-0.56 + 1.05 * slash_arc) * hand_sign + pose.strafe_roll_rad)
                * Quat::from_rotation_x(-0.22 + spin_rad + lock_tilt - 0.55 * slash_arc);

            let model = Mat4::from_scale_rotation_translation(Vec3::ONE, rot, pos).to_cols_array_2d();
            // [0] Obsidian curved handle/blade/ring, [1] Silver inner bevel, [2] Glowing violet runes (unlit)
            self.vm_karambit_instances.push(InstanceRaw {
                model,
                color_and_flags: [0.094, 0.102, 0.141, 32.0],
            });
            self.vm_karambit_instances.push(InstanceRaw {
                model,
                color_and_flags: [0.796, 0.835, 0.882, 32.0],
            });
            self.vm_karambit_instances.push(InstanceRaw {
                model,
                color_and_flags: [0.690, 0.380, 0.988, 16.0 + 32.0],
            });
            return;
        }

        let ads = pose.ads_blend.clamp(0.0, 1.0);
        let (hip_pos, ads_pos, muzzle_y, muzzle_z, flash_scale, parts) =
            weapon_viewmodel_recipe(pose.weapon);

        let cant_shift_x = -(pose.bolt_roll_rad / 0.25).clamp(0.0, 1.2) * 0.025 * hand_sign;
        let base_pos = Vec3::new(
            (hip_pos[0] + (ads_pos[0] - hip_pos[0]) * ads) * hand_sign
                + cant_shift_x
                + pose.sway_x,
            hip_pos[1]
                + (ads_pos[1] - hip_pos[1]) * ads
                + pose.sway_y
                + pose.draw_offset_y
                + pose.reload_drop_y
                - pose.recoil_pitch_rad * 0.08,
            hip_pos[2] + (ads_pos[2] - hip_pos[2]) * ads + pose.recoil_kick_z,
        );

        let base_yaw = -0.055 * (1.0 - 0.72 * ads) * hand_sign;
        let gun_rot = Quat::from_rotation_y(base_yaw)
            * Quat::from_rotation_x(
                pose.recoil_pitch_rad + pose.draw_pitch_rad + pose.reload_tilt_pitch_rad,
            )
            * Quat::from_rotation_z(
                pose.strafe_roll_rad
                    + (pose.reload_tilt_roll_rad + pose.bolt_roll_rad) * hand_sign,
            );

        for part in parts {
            let role_offset = match part.role {
                VmPartRole::Body => Vec3::ZERO,
                VmPartRole::Magazine => pose.mag_offset,
                VmPartRole::Bolt => Vec3::new(0.0, 0.0, pose.bolt_offset_z),
            };
            let local_base = Vec3::new(part.offset[0] * hand_sign, part.offset[1], part.offset[2]);
            let (local_pos, part_rot) = if matches!(part.role, VmPartRole::Bolt)
                && pose.bolt_handle_rot_rad.abs() > 1e-4
            {
                let pivot = Vec3::new(0.016 * hand_sign, part.offset[1], part.offset[2]);
                let handle_lift = Quat::from_rotation_z(pose.bolt_handle_rot_rad * hand_sign);
                let swung = pivot + handle_lift * (local_base - pivot) + role_offset;
                (
                    swung,
                    gun_rot * handle_lift * Quat::from_rotation_x(part.pitch_deg.to_radians()),
                )
            } else {
                (
                    local_base + role_offset,
                    gun_rot * Quat::from_rotation_x(part.pitch_deg.to_radians()),
                )
            };
            let world_center = base_pos + gun_rot * local_pos;
            let model = Mat4::from_scale_rotation_translation(
                Vec3::from_array(part.size),
                part_rot,
                world_center,
            );
            let inst = InstanceRaw {
                model: model.to_cols_array_2d(),
                color_and_flags: [part.color[0], part.color[1], part.color[2], part.flags as f32],
            };
            match part.shape {
                VmShape::Box => {
                    if self.vm_box_instances.len() < MAX_VM_INSTANCES {
                        self.vm_box_instances.push(inst);
                    }
                }
                VmShape::Cylinder => {
                    if self.vm_cyl_instances.len() < MAX_VM_INSTANCES {
                        self.vm_cyl_instances.push(inst);
                    }
                }
            }
        }

        if pose.show_muzzle_flash {
            let flash_center = base_pos + gun_rot * Vec3::new(0.0, muzzle_y, muzzle_z - 0.025);
            for (angle_deg, col, scale_mult) in [
                (0.0_f32, [1.0, 0.76, 0.24], 1.0_f32),
                (45.0_f32, [1.0, 0.94, 0.68], 0.78_f32),
            ] {
                if self.vm_box_instances.len() >= MAX_VM_INSTANCES {
                    break;
                }
                let f_rot = gun_rot * Quat::from_rotation_z(angle_deg.to_radians());
                let s = flash_scale * scale_mult;
                let model = Mat4::from_scale_rotation_translation(
                    Vec3::new(s, s * 0.28, 0.015),
                    f_rot,
                    flash_center,
                );
                self.vm_box_instances.push(InstanceRaw {
                    model: model.to_cols_array_2d(),
                    color_and_flags: [col[0], col[1], col[2], 16.0],
                });
            }
        }
    }

    pub fn populate_arena_and_targets(
        &mut self,
        arena: &ArenaWorld,
        targets: &[RangeTarget],
        hitbox: &AgentHitboxSpec,
        tracers: &[TracerVisual],
        alpha: f32,
        shadows: ShadowMode,
    ) {
        self.clear();

        // Metric floor slab (1.0m grid + 10/20/30m distance markers)
        let floor_w = arena.player_bounds.max.x - arena.player_bounds.min.x + 2.0;
        let floor_d = arena.player_bounds.max.z - arena.player_bounds.min.z + 2.0;
        let floor_cx = (arena.player_bounds.min.x + arena.player_bounds.max.x) * 0.5;
        let floor_cz = (arena.player_bounds.min.z + arena.player_bounds.max.z) * 0.5;
        self.push_box(
            Vec3::new(floor_cx, -0.05, floor_cz),
            Vec3::new(floor_w, 0.10, floor_d),
            Quat::IDENTITY,
            [0.14, 0.16, 0.19],
            1,
        );

        // Static walls and Ascent-style cover boxes
        for blk in &arena.blocks {
            let flags = if blk.show_head_trim { 2 } else { 0 };
            self.push_box(
                blk.bounds.center(),
                blk.bounds.size(),
                Quat::IDENTITY,
                blk.color,
                flags,
            );
        }

        // Interpolated bots (Enemy Fresnel Rim flags: 4 = body, 12 = head)
        for t in targets {
            if !t.is_alive() {
                continue;
            }
            let pos = t.interpolated_pos(alpha);
            self.push_articulated_bot(
                BotPoseQuery {
                    foot_pos: pos,
                    yaw_rad: t.yaw_rad,
                    crouch_t: t.crouch_t,
                    stride_phase: 0.0,
                    stride_amp: 0.0,
                },
                hitbox,
                shadows,
            );
        }

        self.push_tracers(tracers);
    }

    pub fn populate_drill_scene(
        &mut self,
        arena: &ArenaWorld,
        bot_snapshots: &[BotRenderSnapshot],
        hitbox: &AgentHitboxSpec,
        tracers: &[TracerVisual],
        alpha: f32,
        shadows: ShadowMode,
    ) {
        self.clear();

        let floor_w = arena.player_bounds.max.x - arena.player_bounds.min.x + 2.0;
        let floor_d = arena.player_bounds.max.z - arena.player_bounds.min.z + 2.0;
        let floor_cx = (arena.player_bounds.min.x + arena.player_bounds.max.x) * 0.5;
        let floor_cz = (arena.player_bounds.min.z + arena.player_bounds.max.z) * 0.5;
        self.push_box(
            Vec3::new(floor_cx, -0.05, floor_cz),
            Vec3::new(floor_w, 0.10, floor_d),
            Quat::IDENTITY,
            [0.14, 0.16, 0.19],
            1,
        );

        for blk in &arena.blocks {
            let flags = if blk.show_head_trim { 2 } else { 0 };
            self.push_box(
                blk.bounds.center(),
                blk.bounds.size(),
                Quat::IDENTITY,
                blk.color,
                flags,
            );
        }

        for snap in bot_snapshots {
            if !snap.alive {
                continue;
            }
            let pos = snap.prev_pos.lerp(snap.pos, alpha.clamp(0.0, 1.0));
            self.push_articulated_bot(
                BotPoseQuery {
                    foot_pos: pos,
                    yaw_rad: snap.yaw_rad,
                    crouch_t: snap.crouch_t,
                    stride_phase: snap.stride_phase,
                    stride_amp: snap.stride_amp,
                },
                hitbox,
                shadows,
            );
        }

        self.push_tracers(tracers);
    }

    /// Appends instanced Gridshot target spheres and 60 ms pop rings (zero allocations).
    pub fn push_gridshot_targets(
        &mut self,
        targets: &[(Vec3, f32)],
        pop_flashes: &[(Vec3, f32, f32)],
        highlight: EnemyHighlightColor,
    ) {
        let sphere_col = match highlight {
            EnemyHighlightColor::Red => [1.0, 0.275, 0.333],
            EnemyHighlightColor::Purple | EnemyHighlightColor::Yellow => [0.0, 0.90, 1.0],
        };
        for &(pos, radius) in targets {
            self.push_sphere(pos, Vec3::splat(radius * 2.0), sphere_col, 4 | 8);
        }
        for &(pos, radius, frac) in pop_flashes {
            let expand = 1.0 + 0.55 * frac.clamp(0.0, 1.0);
            let fade = 1.0 - frac.clamp(0.0, 1.0);
            let col = [
                sphere_col[0] * fade + 0.9 * (1.0 - fade),
                sphere_col[1] * fade + 0.9 * (1.0 - fade),
                sphere_col[2] * fade + 0.9 * (1.0 - fade),
            ];
            self.push_sphere(pos, Vec3::splat(radius * 2.0 * expand), col, 16);
        }
    }

    fn push_articulated_bot(
        &mut self,
        pose: BotPoseQuery,
        hitbox: &AgentHitboxSpec,
        shadows: ShadowMode,
    ) {
        let shoulder_col = [0.28, 0.31, 0.38];
        let torso_col = [0.23, 0.25, 0.30];
        let limb_col = [0.19, 0.21, 0.26];
        let head_col = [0.84, 0.76, 0.68];

        let layout = hitbox.articulated_layout(
            pose.foot_pos,
            pose.yaw_rad,
            pose.crouch_t,
            pose.stride_phase,
            pose.stride_amp,
        );

        self.push_sphere(
            layout.head_center,
            Vec3::splat(layout.head_visual_radius * 2.0),
            head_col,
            4 | 8,
        );
        self.push_box(
            layout.neck.center,
            layout.neck.size,
            layout.neck.rot,
            limb_col,
            4,
        );
        self.push_box(
            layout.shoulders.center,
            layout.shoulders.size,
            layout.shoulders.rot,
            shoulder_col,
            4,
        );
        self.push_box(
            layout.upper_chest.center,
            layout.upper_chest.size,
            layout.upper_chest.rot,
            torso_col,
            4,
        );
        self.push_box(
            layout.pelvis.center,
            layout.pelvis.size,
            layout.pelvis.rot,
            limb_col,
            4,
        );

        for arm in [
            layout.left_upper_arm,
            layout.left_forearm,
            layout.right_upper_arm,
            layout.right_forearm,
        ] {
            self.push_box(arm.center, arm.size, arm.rot, torso_col, 4);
        }
        for leg in [
            layout.left_thigh,
            layout.left_shin,
            layout.right_thigh,
            layout.right_shin,
        ] {
            self.push_box(leg.center, leg.size, leg.rot, limb_col, 4);
        }

        if shadows == ShadowMode::Simple {
            self.push_box(
                Vec3::new(pose.foot_pos.x, 0.004, pose.foot_pos.z),
                Vec3::new(0.58, 0.008, 0.42),
                layout.facing_rot,
                [0.06, 0.07, 0.09],
                16,
            );
        }
    }

    fn push_tracers(&mut self, tracers: &[TracerVisual]) {
        for tr in tracers {
            if tr.life_sec <= 0.0 {
                continue;
            }
            let diff = tr.end - tr.start;
            let len = diff.length();
            if len > 0.05 {
                let dir = diff / len;
                let rot = Quat::from_rotation_arc(Vec3::Z, dir);
                let mid = (tr.start + tr.end) * 0.5;
                let col = if tr.is_headshot {
                    [1.0, 0.35, 0.25]
                } else {
                    [1.0, 0.86, 0.45]
                };
                self.push_box(mid, Vec3::new(0.015, 0.015, len), rot, col, 16);
            }
        }
    }
}

/// Pure surface configuration state tracker guarding against zero-size configure panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceGuardState {
    pub is_surface_configured: bool,
    pub width: u32,
    pub height: u32,
}

impl SurfaceGuardState {
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        let valid = width > 0 && height > 0;
        Self {
            is_surface_configured: valid,
            width,
            height,
        }
    }

    /// Updates tracked size; returns `true` only if `surface.configure` should be invoked.
    pub fn on_resize(&mut self, new_width: u32, new_height: u32) -> bool {
        if new_width == 0 || new_height == 0 {
            self.is_surface_configured = false;
            return false;
        }
        self.width = new_width;
        self.height = new_height;
        self.is_surface_configured = true;
        true
    }

    #[must_use]
    pub const fn can_render(&self, window_minimized: Option<bool>) -> bool {
        self.is_surface_configured
            && !matches!(window_minimized, Some(true))
            && self.width > 0
            && self.height > 0
    }
}

/// Complete `wgpu` instanced 3D scene + `egui` overlay renderer.
pub struct RenderContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub surface: Option<wgpu::Surface<'static>>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    pub surface_guard: SurfaceGuardState,
    pub adapter_name: String,
    pub supported_present_modes: Vec<wgpu::PresentMode>,
    pub supports_msaa_2x: bool,
    pub supports_msaa_4x: bool,
    pub egui_renderer: egui_wgpu::Renderer,

    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    box_mesh: MeshSlice,
    sphere_mesh: MeshSlice,
    cylinder_mesh: MeshSlice,
    karambit_body_mesh: MeshSlice,
    karambit_edge_mesh: MeshSlice,
    karambit_core_mesh: MeshSlice,
    instance_buffer: wgpu::Buffer,
    vm_instance_buffer: wgpu::Buffer,
    uniform_buffer: wgpu::Buffer,
    vm_uniform_buffer: wgpu::Buffer,
    scene_bind_group: wgpu::BindGroup,
    vm_bind_group: wgpu::BindGroup,
    scene_pipeline_1x: wgpu::RenderPipeline,
    scene_pipeline_2x: Option<wgpu::RenderPipeline>,
    scene_pipeline_4x: Option<wgpu::RenderPipeline>,

    blit_pipeline: wgpu::RenderPipeline,
    blit_bind_group_layout: wgpu::BindGroupLayout,
    blit_sampler: wgpu::Sampler,
    offscreen: OffscreenTargets,
    active_graphics: GraphicsSettings,
}

impl RenderContext {
    /// Initializes DX12/Vulkan `wgpu` device, instanced 3D pipelines, and `egui` renderer.
    pub fn new(window: Arc<Window>, settings: GraphicsSettings) -> Result<Self, RenderError> {
        let size = window.inner_size();
        let initial_valid = size.width > 0 && size.height > 0;
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });

        let surface = instance.create_surface(Arc::clone(&window))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))?;

        let adapter_name = adapter.get_info().name;
        let has_adapter_fmt_features = adapter
            .features()
            .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
        let required_features = if has_adapter_fmt_features {
            wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
        } else {
            wgpu::Features::empty()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("val_aim_trainer_device"),
            required_features,
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))?;

        let capabilities = surface.get_capabilities(&adapter);
        let surface_format = capabilities
            .formats
            .iter()
            .copied()
            .find(|fmt| fmt.is_srgb())
            .or_else(|| capabilities.formats.first().copied())
            .ok_or(RenderError::NoSurfaceFormat)?;

        let supported_present_modes = capabilities.present_modes;
        let chosen_present = resolve_present_mode(&supported_present_modes, settings.present_mode);
        let alpha_mode = capabilities
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);

        let default_config = surface
            .get_default_config(&adapter, width, height)
            .ok_or(RenderError::NoSurfaceFormat)?;

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width,
            height,
            present_mode: chosen_present,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
            ..default_config
        };
        let surface_guard = SurfaceGuardState::new(size.width, size.height);
        if surface_guard.is_surface_configured && initial_valid {
            surface.configure(&device, &config);
        }

        let fmt_flags = adapter.get_texture_format_features(surface_format).flags;
        let depth_flags = adapter
            .get_texture_format_features(wgpu::TextureFormat::Depth32Float)
            .flags;
        let supports_msaa_2x = has_adapter_fmt_features
            && fmt_flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X2)
            && depth_flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X2);
        let supports_msaa_4x = !has_adapter_fmt_features
            || (fmt_flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4)
                && depth_flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4));

        let (
            vertices,
            indices,
            box_mesh,
            sphere_mesh,
            cylinder_mesh,
            karambit_body_mesh,
            karambit_edge_mesh,
            karambit_core_mesh,
        ) = build_geometry();
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene_vertex_buffer"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene_index_buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene_instance_buffer"),
            size: (MAX_INSTANCES * 2 * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vm_instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vm_instance_buffer"),
            size: (MAX_VM_INSTANCES * 2 * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene_uniform_buffer"),
            contents: bytemuck::bytes_of(&SceneUniforms {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                camera_pos: [0.0, 1.64, 0.0, 1.0],
                highlight_color: settings.enemy_highlight.rgb(),
                sun_dir_and_shadows: [0.45, 0.82, 0.35, 1.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let vm_uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("vm_uniform_buffer"),
            contents: bytemuck::bytes_of(&SceneUniforms {
                view_proj: Mat4::IDENTITY.to_cols_array_2d(),
                camera_pos: [0.0, 0.0, 0.0, 1.0],
                highlight_color: settings.enemy_highlight.rgb(),
                sun_dir_and_shadows: [0.35, 0.85, 0.35, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    has_dynamic_offset: false,
                    min_binding_size: None,
                    ty: wgpu::BufferBindingType::Uniform,
                },
                count: None,
            }],
        });

        let scene_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene_bg"),
            layout: &scene_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        let vm_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vm_bg"),
            layout: &scene_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: vm_uniform_buffer.as_entire_binding(),
            }],
        });

        let scene_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene_layout"),
            bind_group_layouts: &[Some(&scene_bgl)],
            immediate_size: 0,
        });

        let scene_pipeline_1x =
            create_scene_pipeline(&device, &scene_layout, &scene_shader, surface_format, 1);
        let scene_pipeline_2x = supports_msaa_2x
            .then(|| create_scene_pipeline(&device, &scene_layout, &scene_shader, surface_format, 2));
        let scene_pipeline_4x = supports_msaa_4x
            .then(|| create_scene_pipeline(&device, &scene_layout, &scene_shader, surface_format, 4));

        // Blit pipeline for clean render-scale upsampling + MSAA resolve presentation
        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("blit_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("blit.wgsl").into()),
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blit_layout"),
            bind_group_layouts: &[Some(&blit_bgl)],
            immediate_size: 0,
        });
        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit_pipeline"),
            layout: Some(&blit_layout),
            vertex: wgpu::VertexState {
                module: &blit_shader,
                entry_point: Some("vs_blit"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &blit_shader,
                entry_point: Some("fs_blit"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let clamped_samples = resolve_msaa_samples(settings.msaa, supports_msaa_2x, supports_msaa_4x);
        let offscreen = create_offscreen_targets(
            &device,
            &blit_bgl,
            &blit_sampler,
            surface_format,
            scaled_dim(width, settings.render_scale),
            scaled_dim(height, settings.render_scale),
            clamped_samples,
        );

        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            surface_format,
            RendererOptions {
                msaa_samples: 1,
                depth_stencil_format: None,
                dithering: true,
                predictable_texture_filtering: false,
            },
        );

        Ok(Self {
            instance,
            adapter,
            surface: Some(surface),
            device,
            queue,
            config,
            surface_guard,
            adapter_name,
            supported_present_modes,
            supports_msaa_2x,
            supports_msaa_4x,
            egui_renderer,
            vertex_buffer,
            index_buffer,
            box_mesh,
            sphere_mesh,
            cylinder_mesh,
            karambit_body_mesh,
            karambit_edge_mesh,
            karambit_core_mesh,
            instance_buffer,
            vm_instance_buffer,
            uniform_buffer,
            vm_uniform_buffer,
            scene_bind_group,
            vm_bind_group,
            scene_pipeline_1x,
            scene_pipeline_2x,
            scene_pipeline_4x,
            blit_pipeline,
            blit_bind_group_layout: blit_bgl,
            blit_sampler,
            offscreen,
            active_graphics: settings,
        })
    }

    pub fn apply_graphics_settings(&mut self, settings: GraphicsSettings) {
        let mut needs_surface = false;
        let wanted_present = resolve_present_mode(&self.supported_present_modes, settings.present_mode);
        if self.config.present_mode != wanted_present {
            self.config.present_mode = wanted_present;
            needs_surface = true;
        }
        if needs_surface
            && self.surface_guard.can_render(None)
            && let Some(surface) = self.surface.as_ref()
        {
            surface.configure(&self.device, &self.config);
        }

        let target_w = scaled_dim(self.config.width, settings.render_scale);
        let target_h = scaled_dim(self.config.height, settings.render_scale);
        let target_msaa =
            resolve_msaa_samples(settings.msaa, self.supports_msaa_2x, self.supports_msaa_4x);
        if target_w != self.offscreen.width
            || target_h != self.offscreen.height
            || target_msaa != self.offscreen.msaa_samples
        {
            self.offscreen = create_offscreen_targets(
                &self.device,
                &self.blit_bind_group_layout,
                &self.blit_sampler,
                self.config.format,
                target_w,
                target_h,
                target_msaa,
            );
        }
        self.active_graphics = settings;
    }

    /// Reconfigures swapchain & offscreen render targets on window resize, guarding against 0x0.
    pub fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if !self.surface_guard.on_resize(new_size.width, new_size.height) {
            return;
        }
        self.config.width = new_size.width;
        self.config.height = new_size.height;
        if let Some(surface) = self.surface.as_ref() {
            surface.configure(&self.device, &self.config);
        }
        self.apply_graphics_settings(self.active_graphics);
    }

    fn recreate_surface(&mut self, window: &Arc<Window>) -> Result<(), RenderError> {
        let size = window.inner_size();
        if !self.surface_guard.on_resize(size.width, size.height) {
            return Ok(());
        }
        // Drop old surface BEFORE creating a new one (DirectComposition allows one target per HWND).
        self.surface = None;
        let surface = self.instance.create_surface(Arc::clone(window))?;
        self.config.width = size.width;
        self.config.height = size.height;
        let _ = surface.get_capabilities(&self.adapter);
        surface.configure(&self.device, &self.config);
        self.surface = Some(surface);
        Ok(())
    }

    /// Renders the 3D metric arena + bots + tracers, blits to swapchain, then draws crisp native `egui` HUD.
    pub fn render_frame(
        &mut self,
        window: &Arc<Window>,
        params: RenderFrameParams<'_>,
    ) -> Result<(), RenderError> {
        let RenderFrameParams {
            view_proj,
            viewmodel_proj,
            camera_pos,
            batch,
            paint_jobs,
            textures_delta,
            pixels_per_point,
        } = params;

        for (id, image_deltas) in textures_delta.set.drain() {
            for delta in image_deltas {
                self.egui_renderer
                    .update_texture(&self.device, &self.queue, id, &delta);
            }
        }

        let live_size = window.inner_size();
        if live_size.width == 0 || live_size.height == 0 {
            self.surface_guard.is_surface_configured = false;
        }

        if !self.surface_guard.can_render(window.is_minimized()) {
            for id in textures_delta.free.drain() {
                self.egui_renderer.free_texture(&id);
            }
            return Ok(());
        }

        let Some(surface) = self.surface.as_ref() else {
            self.recreate_surface(window)?;
            for id in textures_delta.free.drain() {
                self.egui_renderer.free_texture(&id);
            }
            return Ok(());
        };

        let (output_frame, suboptimal) = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Outdated => {
                if self.surface_guard.can_render(window.is_minimized()) {
                    surface.configure(&self.device, &self.config);
                }
                for id in textures_delta.free.drain() {
                    self.egui_renderer.free_texture(&id);
                }
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.recreate_surface(window)?;
                for id in textures_delta.free.drain() {
                    self.egui_renderer.free_texture(&id);
                }
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => {
                for id in textures_delta.free.drain() {
                    self.egui_renderer.free_texture(&id);
                }
                return Ok(());
            }
        };

        // Upload scene uniforms & pre-allocated instance slices with zero allocations
        let shadows_on = if self.active_graphics.shadows == ShadowMode::Simple {
            1.0
        } else {
            0.0
        };
        let uniforms = SceneUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: [camera_pos.x, camera_pos.y, camera_pos.z, 1.0],
            highlight_color: self.active_graphics.enemy_highlight.rgb(),
            sun_dir_and_shadows: [0.45, 0.82, 0.35, shadows_on],
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let box_count = batch.box_instances.len() as u32;
        let sphere_count = batch.sphere_instances.len() as u32;
        let inst_stride = std::mem::size_of::<InstanceRaw>() as u64;
        if box_count > 0 {
            self.queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&batch.box_instances),
            );
        }
        let sphere_offset_bytes = u64::from(box_count) * inst_stride;
        if sphere_count > 0 {
            self.queue.write_buffer(
                &self.instance_buffer,
                sphere_offset_bytes,
                bytemuck::cast_slice(&batch.sphere_instances),
            );
        }

        let vm_box_count = batch.vm_box_instances.len() as u32;
        let vm_cyl_count = batch.vm_cyl_instances.len() as u32;
        let vm_karambit_count = batch.vm_karambit_instances.len() as u32;
        let has_viewmodel = vm_box_count > 0 || vm_cyl_count > 0 || vm_karambit_count == 3;
        let vm_cyl_offset_bytes = u64::from(vm_box_count) * inst_stride;
        let vm_karambit_offset_bytes = vm_cyl_offset_bytes + u64::from(vm_cyl_count) * inst_stride;
        if has_viewmodel {
            let vm_uniforms = SceneUniforms {
                view_proj: viewmodel_proj.to_cols_array_2d(),
                camera_pos: [0.0, 0.0, 0.0, 1.0],
                highlight_color: self.active_graphics.enemy_highlight.rgb(),
                sun_dir_and_shadows: [0.35, 0.85, 0.35, 0.0],
            };
            self.queue
                .write_buffer(&self.vm_uniform_buffer, 0, bytemuck::bytes_of(&vm_uniforms));
            if vm_box_count > 0 {
                self.queue.write_buffer(
                    &self.vm_instance_buffer,
                    0,
                    bytemuck::cast_slice(&batch.vm_box_instances),
                );
            }
            if vm_cyl_count > 0 {
                self.queue.write_buffer(
                    &self.vm_instance_buffer,
                    vm_cyl_offset_bytes,
                    bytemuck::cast_slice(&batch.vm_cyl_instances),
                );
            }
            if vm_karambit_count > 0 {
                self.queue.write_buffer(
                    &self.vm_instance_buffer,
                    vm_karambit_offset_bytes,
                    bytemuck::cast_slice(&batch.vm_karambit_instances),
                );
            }
        }

        let swapchain_view = output_frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("main_frame_encoder"),
            });

        // 1. 3D Scene Pass + Dedicated Depth-Cleared FPP Viewmodel Pass
        {
            let (color_view, resolve_target) = match &self.offscreen.msaa_view {
                Some(msaa_v) => (msaa_v, Some(&self.offscreen.color_view)),
                None => (&self.offscreen.color_view, None),
            };
            let pipeline = match self.offscreen.msaa_samples {
                4 => self
                    .scene_pipeline_4x
                    .as_ref()
                    .unwrap_or(&self.scene_pipeline_1x),
                2 => self
                    .scene_pipeline_2x
                    .as_ref()
                    .unwrap_or(&self.scene_pipeline_1x),
                _ => &self.scene_pipeline_1x,
            };

            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("scene_3d_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: color_view,
                        resolve_target: if has_viewmodel { None } else { resolve_target },
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.09,
                                g: 0.12,
                                b: 0.16,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.offscreen.depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });

                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.scene_bind_group, &[]);
                pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

                if box_count > 0 {
                    pass.set_vertex_buffer(1, self.instance_buffer.slice(..sphere_offset_bytes));
                    pass.draw_indexed(
                        self.box_mesh.index_offset
                            ..self.box_mesh.index_offset + self.box_mesh.index_count,
                        self.box_mesh.base_vertex,
                        0..box_count,
                    );
                }
                if sphere_count > 0 {
                    let end_bytes = sphere_offset_bytes + u64::from(sphere_count) * inst_stride;
                    pass.set_vertex_buffer(
                        1,
                        self.instance_buffer.slice(sphere_offset_bytes..end_bytes),
                    );
                    pass.draw_indexed(
                        self.sphere_mesh.index_offset
                            ..self.sphere_mesh.index_offset + self.sphere_mesh.index_count,
                        self.sphere_mesh.base_vertex,
                        0..sphere_count,
                    );
                }
            }

            if has_viewmodel {
                let mut vm_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("viewmodel_3d_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: color_view,
                        resolve_target,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.offscreen.depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });

                vm_pass.set_pipeline(pipeline);
                vm_pass.set_bind_group(0, &self.vm_bind_group, &[]);
                vm_pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                vm_pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

                if vm_box_count > 0 {
                    vm_pass.set_vertex_buffer(
                        1,
                        self.vm_instance_buffer.slice(..vm_cyl_offset_bytes),
                    );
                    vm_pass.draw_indexed(
                        self.box_mesh.index_offset
                            ..self.box_mesh.index_offset + self.box_mesh.index_count,
                        self.box_mesh.base_vertex,
                        0..vm_box_count,
                    );
                }
                if vm_cyl_count > 0 {
                    let end_bytes = vm_cyl_offset_bytes + u64::from(vm_cyl_count) * inst_stride;
                    vm_pass.set_vertex_buffer(
                        1,
                        self.vm_instance_buffer.slice(vm_cyl_offset_bytes..end_bytes),
                    );
                    vm_pass.draw_indexed(
                        self.cylinder_mesh.index_offset
                            ..self.cylinder_mesh.index_offset + self.cylinder_mesh.index_count,
                        self.cylinder_mesh.base_vertex,
                        0..vm_cyl_count,
                    );
                }
                if vm_karambit_count == 3 {
                    for (slot, slice) in [
                        self.karambit_body_mesh,
                        self.karambit_edge_mesh,
                        self.karambit_core_mesh,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let off = vm_karambit_offset_bytes + (slot as u64) * inst_stride;
                        vm_pass.set_vertex_buffer(
                            1,
                            self.vm_instance_buffer.slice(off..off + inst_stride),
                        );
                        vm_pass.draw_indexed(
                            slice.index_offset..slice.index_offset + slice.index_count,
                            slice.base_vertex,
                            0..1,
                        );
                    }
                }
            }
        }

        // 2. Native-resolution swapchain pass: Blit 3D scene + Render egui HUD & crosshair
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };
        let user_buffers = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            paint_jobs,
            &screen_descriptor,
        );

        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("blit_and_egui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &swapchain_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            render_pass.set_pipeline(&self.blit_pipeline);
            render_pass.set_bind_group(0, &self.offscreen.blit_bind_group, &[]);
            render_pass.draw(0..3, 0..1);

            let mut pass = render_pass.forget_lifetime();
            self.egui_renderer
                .render(&mut pass, paint_jobs, &screen_descriptor);
        }

        self.queue.submit(
            user_buffers
                .into_iter()
                .chain(std::iter::once(encoder.finish())),
        );

        for id in textures_delta.free.drain() {
            self.egui_renderer.free_texture(&id);
        }

        window.pre_present_notify();
        self.queue.present(output_frame);

        if suboptimal
            && self.surface_guard.can_render(window.is_minimized())
            && let Some(surface) = self.surface.as_ref()
        {
            surface.configure(&self.device, &self.config);
        }
        Ok(())
    }
}

fn scaled_dim(base: u32, scale: RenderScale) -> u32 {
    ((base.max(1) as f32) * scale.factor()).round().max(1.0) as u32
}

fn resolve_present_mode(
    supported: &[wgpu::PresentMode],
    wanted: PresentModeSetting,
) -> wgpu::PresentMode {
    let target = wanted.to_wgpu();
    if supported.contains(&target) {
        return target;
    }
    if supported.contains(&wgpu::PresentMode::Mailbox) {
        return wgpu::PresentMode::Mailbox;
    }
    if supported.contains(&wgpu::PresentMode::Immediate) {
        return wgpu::PresentMode::Immediate;
    }
    wgpu::PresentMode::Fifo
}

fn resolve_msaa_samples(msaa: MsaaMode, sup_2x: bool, sup_4x: bool) -> u32 {
    match msaa.sample_count() {
        4 if sup_4x => 4,
        2 if sup_2x => 2,
        4 if sup_2x => 2,
        _ => 1,
    }
}

fn create_scene_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene_pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<InstanceRaw>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        2 => Float32x4,
                        3 => Float32x4,
                        4 => Float32x4,
                        5 => Float32x4,
                        6 => Float32x4,
                    ],
                }),
            ],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: Some(wgpu::Face::Back),
            front_face: wgpu::FrontFace::Ccw,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn create_offscreen_targets(
    device: &wgpu::Device,
    blit_bgl: &wgpu::BindGroupLayout,
    blit_sampler: &wgpu::Sampler,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    msaa_samples: u32,
) -> OffscreenTargets {
    let extent = wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    };
    let color_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene_color_target"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let msaa_view = (msaa_samples > 1).then(|| {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene_msaa_target"),
            size: extent,
            mip_level_count: 1,
            sample_count: msaa_samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    });

    let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene_depth_target"),
        size: extent,
        mip_level_count: 1,
        sample_count: msaa_samples,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let blit_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blit_bg"),
        layout: blit_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&color_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(blit_sampler),
            },
        ],
    });

    OffscreenTargets {
        width,
        height,
        msaa_samples,
        color_view,
        msaa_view,
        depth_view,
        blit_bind_group,
    }
}

fn push_tri(verts: &mut Vec<Vertex>, indices: &mut Vec<u32>, a: Vec3, b: Vec3, c: Vec3) {
    let base = verts.len() as u32;
    let n = (b - a).cross(c - a).normalize_or(Vec3::Y).to_array();
    verts.push(Vertex { pos: a.to_array(), normal: n });
    verts.push(Vertex { pos: b.to_array(), normal: n });
    verts.push(Vertex { pos: c.to_array(), normal: n });
    indices.extend_from_slice(&[base, base + 1, base + 2]);
}

fn push_quad(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    p0: Vec3,
    p1: Vec3,
    p2: Vec3,
    p3: Vec3,
) {
    let base = verts.len() as u32;
    let n = (p1 - p0).cross(p2 - p0).normalize_or(Vec3::Y).to_array();
    verts.push(Vertex { pos: p0.to_array(), normal: n });
    verts.push(Vertex { pos: p1.to_array(), normal: n });
    verts.push(Vertex { pos: p2.to_array(), normal: n });
    verts.push(Vertex { pos: p3.to_array(), normal: n });
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn push_karambit_extruded_section(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    pts: &[(f32, f32, f32)],
) {
    // Each cross-section point: (y, z, half_thickness_x)
    for w in pts.windows(2) {
        let (y0, z0, x0) = w[0];
        let (y1, z1, x1) = w[1];
        let r0 = Vec3::new(x0, y0, z0);
        let l0 = Vec3::new(-x0, y0, z0);
        let r1 = Vec3::new(x1, y1, z1);
        let l1 = Vec3::new(-x1, y1, z1);
        // Spine top and opposite faces are connected by caller across pairs
        push_quad(verts, indices, r0, l0, l1, r1);
    }
}

fn build_geometry() -> (
    Vec<Vertex>,
    Vec<u32>,
    MeshSlice,
    MeshSlice,
    MeshSlice,
    MeshSlice,
    MeshSlice,
    MeshSlice,
) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();

    // 1. Unit Cube centered at origin with side length 1.0
    #[rustfmt::skip]
    let cube_faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, 1.0],  [[-0.5,-0.5, 0.5], [ 0.5,-0.5, 0.5], [ 0.5, 0.5, 0.5], [-0.5, 0.5, 0.5]]),
        ([0.0, 0.0,-1.0],  [[ 0.5,-0.5,-0.5], [-0.5,-0.5,-0.5], [-0.5, 0.5,-0.5], [ 0.5, 0.5,-0.5]]),
        ([1.0, 0.0, 0.0],  [[ 0.5,-0.5, 0.5], [ 0.5,-0.5,-0.5], [ 0.5, 0.5,-0.5], [ 0.5, 0.5, 0.5]]),
        ([-1.0, 0.0, 0.0], [[-0.5,-0.5,-0.5], [-0.5,-0.5, 0.5], [-0.5, 0.5, 0.5], [-0.5, 0.5,-0.5]]),
        ([0.0, 1.0, 0.0],  [[-0.5, 0.5, 0.5], [ 0.5, 0.5, 0.5], [ 0.5, 0.5,-0.5], [-0.5, 0.5,-0.5]]),
        ([0.0,-1.0, 0.0],  [[-0.5,-0.5,-0.5], [ 0.5,-0.5,-0.5], [ 0.5,-0.5, 0.5], [-0.5,-0.5, 0.5]]),
    ];
    for (n, corners) in cube_faces {
        let base = verts.len() as u32;
        for c in corners {
            verts.push(Vertex { pos: c, normal: n });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let box_mesh = MeshSlice {
        index_offset: 0,
        index_count: indices.len() as u32,
        base_vertex: 0,
    };

    // 2. Unit Sphere (radius 0.5, diameter 1.0)
    let sphere_base_vert = verts.len() as i32;
    let sphere_idx_offset = indices.len() as u32;
    let stacks: u32 = 10;
    let slices: u32 = 16;
    for i in 0..=stacks {
        let phi = std::f32::consts::PI * (i as f32) / (stacks as f32);
        let y = phi.cos();
        let r = phi.sin();
        for j in 0..=slices {
            let theta = std::f32::consts::TAU * (j as f32) / (slices as f32);
            let x = r * theta.cos();
            let z = r * theta.sin();
            verts.push(Vertex {
                pos: [x * 0.5, y * 0.5, z * 0.5],
                normal: [x, y, z],
            });
        }
    }
    for i in 0..stacks {
        for j in 0..slices {
            let a = i * (slices + 1) + j;
            let b = a + slices + 1;
            indices.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
        }
    }
    let sphere_mesh = MeshSlice {
        index_offset: sphere_idx_offset,
        index_count: indices.len() as u32 - sphere_idx_offset,
        base_vertex: sphere_base_vert,
    };

    // 3. Closed 12-sided Unit Cylinder aligned along Z in [-0.5, 0.5], radius 0.5
    let cyl_base_vert = verts.len() as i32;
    let cyl_idx_offset = indices.len() as u32;
    let segs: u32 = 12;
    for i in 0..=segs {
        let a = std::f32::consts::TAU * (i as f32) / (segs as f32);
        let nx = a.cos();
        let ny = a.sin();
        verts.push(Vertex {
            pos: [nx * 0.5, ny * 0.5, -0.5],
            normal: [nx, ny, 0.0],
        });
        verts.push(Vertex {
            pos: [nx * 0.5, ny * 0.5, 0.5],
            normal: [nx, ny, 0.0],
        });
    }
    for i in 0..segs {
        let v00 = i * 2;
        let v01 = v00 + 1;
        let v10 = v00 + 2;
        let v11 = v00 + 3;
        indices.extend_from_slice(&[v00, v10, v11, v00, v11, v01]);
    }
    let front_center = (verts.len() as i32 - cyl_base_vert) as u32;
    verts.push(Vertex {
        pos: [0.0, 0.0, 0.5],
        normal: [0.0, 0.0, 1.0],
    });
    let front_ring_start = front_center + 1;
    for i in 0..=segs {
        let a = std::f32::consts::TAU * (i as f32) / (segs as f32);
        verts.push(Vertex {
            pos: [a.cos() * 0.5, a.sin() * 0.5, 0.5],
            normal: [0.0, 0.0, 1.0],
        });
    }
    for i in 0..segs {
        indices.extend_from_slice(&[front_center, front_ring_start + i, front_ring_start + i + 1]);
    }
    let back_center = (verts.len() as i32 - cyl_base_vert) as u32;
    verts.push(Vertex {
        pos: [0.0, 0.0, -0.5],
        normal: [0.0, 0.0, -1.0],
    });
    let back_ring_start = back_center + 1;
    for i in 0..=segs {
        let a = std::f32::consts::TAU * (i as f32) / (segs as f32);
        verts.push(Vertex {
            pos: [a.cos() * 0.5, a.sin() * 0.5, -0.5],
            normal: [0.0, 0.0, -1.0],
        });
    }
    for i in 0..segs {
        indices.extend_from_slice(&[back_center, back_ring_start + i + 1, back_ring_start + i]);
    }
    let cylinder_mesh = MeshSlice {
        index_offset: cyl_idx_offset,
        index_count: indices.len() as u32 - cyl_idx_offset,
        base_vertex: cyl_base_vert,
    };

    // 4. Baked Low-Poly Reaver Karambit (~220 tris total across Body, Silver Edge, Violet Core)
    // Pivot [0, 0, 0] sits squarely inside the hollow octagonal finger ring.
    let k_body_idx = indices.len() as u32;
    let ring_segs = 8_u32;
    let r_out = 0.022_f32;
    let r_in = 0.013_f32;
    let ring_hx = 0.0085_f32;
    for i in 0..ring_segs {
        let a0 = std::f32::consts::TAU * (i as f32) / (ring_segs as f32);
        let a1 = std::f32::consts::TAU * ((i + 1) as f32) / (ring_segs as f32);
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let o0r = Vec3::new(ring_hx, s0 * r_out, c0 * r_out);
        let o1r = Vec3::new(ring_hx, s1 * r_out, c1 * r_out);
        let o0l = Vec3::new(-ring_hx, s0 * r_out, c0 * r_out);
        let o1l = Vec3::new(-ring_hx, s1 * r_out, c1 * r_out);
        let i0r = Vec3::new(ring_hx, s0 * r_in, c0 * r_in);
        let i1r = Vec3::new(ring_hx, s1 * r_in, c1 * r_in);
        let i0l = Vec3::new(-ring_hx, s0 * r_in, c0 * r_in);
        let i1l = Vec3::new(-ring_hx, s1 * r_in, c1 * r_in);
        push_quad(&mut verts, &mut indices, o0r, o1r, o1l, o0l);
        push_quad(&mut verts, &mut indices, i0l, i1l, i1r, i0r);
        push_quad(&mut verts, &mut indices, i0r, i1r, o1r, o0r);
        push_quad(&mut verts, &mut indices, o0l, o1l, i1l, i0l);
    }

    // Faceted Reaver ergonomic handle + curved talon spine profile (extending forward along -Z)
    let spine: [(f32, f32, f32); 9] = [
        (0.014, -0.016, 0.0095),
        (0.016, -0.048, 0.0110),
        (0.020, -0.086, 0.0115),
        (0.024, -0.118, 0.0090),
        (0.018, -0.156, 0.0065),
        (0.002, -0.194, 0.0052),
        (-0.020, -0.226, 0.0038),
        (-0.044, -0.246, 0.0024),
        (-0.064, -0.254, 0.0008),
    ];
    let belly: [(f32, f32, f32); 9] = [
        (-0.014, -0.016, 0.0095),
        (-0.012, -0.048, 0.0110),
        (-0.008, -0.086, 0.0115),
        (-0.002, -0.118, 0.0070),
        (-0.006, -0.154, 0.0045),
        (-0.018, -0.188, 0.0035),
        (-0.036, -0.214, 0.0026),
        (-0.052, -0.234, 0.0018),
        (-0.064, -0.254, 0.0008),
    ];
    push_karambit_extruded_section(&mut verts, &mut indices, &spine);
    for w in 0..8 {
        let (sy0, sz0, sx0) = spine[w];
        let (sy1, sz1, sx1) = spine[w + 1];
        let (by0, bz0, bx0) = belly[w];
        let (by1, bz1, bx1) = belly[w + 1];
        // Right & Left obsidian blade bevel cheeks
        push_quad(
            &mut verts,
            &mut indices,
            Vec3::new(sx0, sy0, sz0),
            Vec3::new(sx1, sy1, sz1),
            Vec3::new(bx1, by1, bz1),
            Vec3::new(bx0, by0, bz0),
        );
        push_quad(
            &mut verts,
            &mut indices,
            Vec3::new(-bx0, by0, bz0),
            Vec3::new(-bx1, by1, bz1),
            Vec3::new(-sx1, sy1, sz1),
            Vec3::new(-sx0, sy0, sz0),
        );
    }
    let karambit_body_mesh = MeshSlice {
        index_offset: k_body_idx,
        index_count: indices.len() as u32 - k_body_idx,
        base_vertex: 0,
    };

    // Silver metallic inner cutting edge bevel along inner concave curve
    let k_edge_idx = indices.len() as u32;
    let sharp_edge: [(f32, f32, f32); 6] = [
        (-0.004, -0.118, 0.0006),
        (-0.014, -0.154, 0.0006),
        (-0.028, -0.188, 0.0005),
        (-0.045, -0.214, 0.0004),
        (-0.058, -0.234, 0.0003),
        (-0.066, -0.256, 0.0002),
    ];
    for w in 0..5 {
        let (by0, bz0, bx0) = belly[w + 3];
        let (by1, bz1, bx1) = belly[w + 4];
        let (ey0, ez0, _) = sharp_edge[w];
        let (ey1, ez1, _) = sharp_edge[w + 1];
        push_quad(
            &mut verts,
            &mut indices,
            Vec3::new(bx0, by0, bz0),
            Vec3::new(bx1, by1, bz1),
            Vec3::new(0.0, ey1, ez1),
            Vec3::new(0.0, ey0, ez0),
        );
        push_quad(
            &mut verts,
            &mut indices,
            Vec3::new(0.0, ey0, ez0),
            Vec3::new(0.0, ey1, ez1),
            Vec3::new(-bx1, by1, bz1),
            Vec3::new(-bx0, by0, bz0),
        );
    }
    let karambit_edge_mesh = MeshSlice {
        index_offset: k_edge_idx,
        index_count: indices.len() as u32 - k_edge_idx,
        base_vertex: 0,
    };

    // Glowing violet Reaver core runes inlaid cleanly along handle guard & talon fuller
    let k_core_idx = indices.len() as u32;
    for (cy, cz, len_z, rad_y, ridge_x) in [
        (0.008, -0.058, 0.014, 0.0045, 0.0122),
        (0.011, -0.095, 0.013, 0.0045, 0.0126),
        (0.006, -0.140, 0.016, 0.0042, 0.0080),
        (-0.010, -0.184, 0.015, 0.0038, 0.0058),
    ] {
        for side in [-1.0_f32, 1.0_f32] {
            let x = side * ridge_x;
            let p_front = Vec3::new(x, cy, cz - len_z);
            let p_back = Vec3::new(x, cy, cz + len_z);
            let p_top = Vec3::new(x + side * 0.002, cy + rad_y, cz);
            let p_bot = Vec3::new(x + side * 0.002, cy - rad_y, cz);
            if side > 0.0 {
                push_tri(&mut verts, &mut indices, p_front, p_bot, p_top);
                push_tri(&mut verts, &mut indices, p_back, p_top, p_bot);
            } else {
                push_tri(&mut verts, &mut indices, p_front, p_top, p_bot);
                push_tri(&mut verts, &mut indices, p_back, p_bot, p_top);
            }
        }
    }
    let karambit_core_mesh = MeshSlice {
        index_offset: k_core_idx,
        index_count: indices.len() as u32 - k_core_idx,
        base_vertex: 0,
    };

    (
        verts,
        indices,
        box_mesh,
        sphere_mesh,
        cylinder_mesh,
        karambit_body_mesh,
        karambit_edge_mesh,
        karambit_core_mesh,
    )
}

#[derive(Clone, Copy)]
enum VmShape {
    Box,
    Cylinder,
}

#[derive(Clone, Copy)]
enum VmPartRole {
    Body,
    Magazine,
    Bolt,
}

#[derive(Clone, Copy)]
struct VmPartSpec {
    offset: [f32; 3],
    size: [f32; 3],
    pitch_deg: f32,
    color: [f32; 3],
    shape: VmShape,
    role: VmPartRole,
    flags: u32,
}

const fn vm_box_role(
    offset: [f32; 3],
    size: [f32; 3],
    pitch_deg: f32,
    color: [f32; 3],
    role: VmPartRole,
    flags: u32,
) -> VmPartSpec {
    VmPartSpec {
        offset,
        size,
        pitch_deg,
        color,
        shape: VmShape::Box,
        role,
        flags,
    }
}

const fn vm_box(offset: [f32; 3], size: [f32; 3], pitch_deg: f32, color: [f32; 3]) -> VmPartSpec {
    vm_box_role(offset, size, pitch_deg, color, VmPartRole::Body, 32)
}

const fn vm_cyl_role(
    offset: [f32; 3],
    size: [f32; 3],
    pitch_deg: f32,
    color: [f32; 3],
    role: VmPartRole,
    flags: u32,
) -> VmPartSpec {
    VmPartSpec {
        offset,
        size,
        pitch_deg,
        color,
        shape: VmShape::Cylinder,
        role,
        flags,
    }
}

const fn vm_cyl(
    offset: [f32; 3],
    size: [f32; 3],
    pitch_deg: f32,
    color: [f32; 3],
    flags: u32,
) -> VmPartSpec {
    vm_cyl_role(offset, size, pitch_deg, color, VmPartRole::Body, flags)
}

const VM_GUNMETAL: [f32; 3] = [0.145, 0.165, 0.204];
const VM_POLYMER: [f32; 3] = [0.086, 0.098, 0.125];
const VM_STEEL: [f32; 3] = [0.361, 0.400, 0.471];
const VM_ACCENT_RED: [f32; 3] = [1.000, 0.275, 0.333];
const VM_ACCENT_CYAN: [f32; 3] = [0.220, 0.741, 0.973];

const RIFLE_PARTS: &[VmPartSpec] = &[
    // Sleek semi-auto Guardian-style marksman receiver + full-length Picatinny rail
    vm_box([0.0, 0.004, 0.01], [0.050, 0.082, 0.36], 0.0, VM_GUNMETAL),
    vm_box([0.0, 0.048, -0.02], [0.040, 0.016, 0.42], 0.0, VM_POLYMER),
    vm_box([0.0, 0.058, -0.02], [0.024, 0.008, 0.38], 0.0, VM_STEEL),
    // Micro-reflex optic frame + radiant crimson reticle dot
    vm_box([0.0, 0.072, 0.04], [0.028, 0.024, 0.056], 0.0, VM_POLYMER),
    vm_box_role([0.0, 0.074, 0.04], [0.007, 0.007, 0.010], 0.0, VM_ACCENT_RED, VmPartRole::Body, 16 | 32),
    // Slim extended floating handguard + steel M-LOK vent slots
    vm_box([0.0, 0.010, -0.25], [0.044, 0.056, 0.24], 0.0, VM_POLYMER),
    vm_box([0.0, 0.016, -0.25], [0.048, 0.012, 0.18], 0.0, VM_STEEL),
    // Front iron post + precision long barrel + 3-prong compensator
    vm_box([0.0, 0.042, -0.35], [0.014, 0.024, 0.022], 0.0, VM_STEEL),
    vm_cyl([0.0, 0.014, -0.49], [0.021, 0.021, 0.28], 0.0, VM_STEEL, 32),
    vm_box([0.0, 0.014, -0.64], [0.028, 0.028, 0.048], 0.0, VM_GUNMETAL),
    // Marksman stock + textured pistol grip
    vm_box([0.0, -0.012, 0.27], [0.040, 0.082, 0.20], 0.0, VM_POLYMER),
    vm_box([0.0, -0.074, 0.11], [0.036, 0.105, 0.048], -18.0, VM_POLYMER),
    // Side charging bolt handle + straight 12-round DMR magazine
    vm_box_role([0.032, 0.028, -0.03], [0.022, 0.013, 0.032], 0.0, VM_STEEL, VmPartRole::Bolt, 32),
    vm_box_role([0.0, -0.088, -0.06], [0.032, 0.115, 0.062], 4.0, VM_GUNMETAL, VmPartRole::Magazine, 32),
    vm_box_role([0.0, -0.145, -0.06], [0.034, 0.014, 0.064], 4.0, VM_ACCENT_RED, VmPartRole::Magazine, 16 | 32),
];

const AWP_PARTS: &[VmPartSpec] = &[
    // Heavy anti-materiel sniper chassis + raised cheek-rest stock
    vm_box([0.0, -0.004, 0.04], [0.062, 0.094, 0.46], 0.0, VM_GUNMETAL),
    vm_box([0.0, -0.014, 0.34], [0.050, 0.102, 0.24], 0.0, VM_POLYMER),
    vm_box([0.0, 0.050, 0.02], [0.036, 0.014, 0.28], 0.0, VM_STEEL),
    // Raised dual-ring 5.0x telescopic scope + objective bell + illuminated lens
    vm_box([0.0, 0.070, -0.04], [0.044, 0.032, 0.024], 0.0, VM_POLYMER),
    vm_box([0.0, 0.070, 0.08], [0.044, 0.032, 0.024], 0.0, VM_POLYMER),
    vm_cyl([0.0, 0.084, 0.01], [0.042, 0.042, 0.28], 0.0, VM_POLYMER, 32),
    vm_cyl([0.0, 0.084, -0.15], [0.058, 0.058, 0.076], 0.0, VM_GUNMETAL, 32),
    vm_cyl([0.0, 0.084, 0.152], [0.036, 0.036, 0.008], 0.0, VM_ACCENT_CYAN, 16 | 32),
    // Heavy fluted barrel + rectangular muzzle brake
    vm_cyl([0.0, 0.018, -0.46], [0.030, 0.030, 0.56], 0.0, VM_STEEL, 32),
    vm_box([0.0, 0.018, -0.76], [0.048, 0.036, 0.075], 0.0, VM_GUNMETAL),
    // Grip + prominent bolt stem & sphere knob + 5-round box magazine
    vm_box([0.0, -0.085, 0.16], [0.040, 0.11, 0.052], -18.0, VM_POLYMER),
    vm_box_role([0.036, 0.024, 0.05], [0.038, 0.013, 0.020], 0.0, VM_STEEL, VmPartRole::Bolt, 32),
    vm_cyl_role([0.056, 0.018, 0.05], [0.022, 0.022, 0.022], 0.0, VM_ACCENT_CYAN, VmPartRole::Bolt, 32),
    vm_box_role([0.0, -0.095, -0.05], [0.042, 0.11, 0.085], 4.0, VM_POLYMER, VmPartRole::Magazine, 32),
];

const SCOUT_PARTS: &[VmPartSpec] = &[
    // Sleek lightweight Scout/Marshal frame (fluted thin barrel, compact 2.5x optic, skeletonized stock)
    vm_box([0.0, 0.002, 0.02], [0.044, 0.068, 0.38], 0.0, VM_STEEL),
    vm_box([0.0, 0.040, 0.00], [0.026, 0.012, 0.24], 0.0, VM_GUNMETAL),
    // Compact low-profile 2.5x scope + front ring + glowing sky lens
    vm_box([0.0, 0.054, -0.02], [0.030, 0.022, 0.018], 0.0, VM_POLYMER),
    vm_box([0.0, 0.054, 0.06], [0.030, 0.022, 0.018], 0.0, VM_POLYMER),
    vm_cyl([0.0, 0.065, 0.01], [0.032, 0.032, 0.20], 0.0, VM_POLYMER, 32),
    vm_cyl([0.0, 0.065, 0.112], [0.026, 0.026, 0.008], 0.0, VM_ACCENT_CYAN, 16 | 32),
    // Slim light forend + thinner fluted barrel + tapered crown (no blocky brake)
    vm_box([0.0, 0.006, -0.24], [0.036, 0.040, 0.16], 0.0, VM_POLYMER),
    vm_cyl([0.0, 0.014, -0.44], [0.018, 0.018, 0.50], 0.0, VM_STEEL, 32),
    vm_cyl([0.0, 0.014, -0.70], [0.022, 0.022, 0.026], 0.0, VM_GUNMETAL, 32),
    // Skeletonized twin-rail stock + pistol grip
    vm_box([0.0, 0.006, 0.29], [0.028, 0.022, 0.18], 0.0, VM_GUNMETAL),
    vm_box([0.0, -0.034, 0.29], [0.024, 0.018, 0.17], -10.0, VM_GUNMETAL),
    vm_box([0.0, -0.008, 0.38], [0.034, 0.088, 0.026], 0.0, VM_POLYMER),
    vm_box([0.0, -0.072, 0.12], [0.032, 0.095, 0.044], -20.0, VM_POLYMER),
    // Agile right-side bolt handle + flush 5-round box mag
    vm_box_role([0.030, 0.022, 0.04], [0.032, 0.011, 0.018], 0.0, VM_STEEL, VmPartRole::Bolt, 32),
    vm_box_role([0.0, -0.066, -0.05], [0.032, 0.062, 0.070], 3.0, VM_POLYMER, VmPartRole::Magazine, 32),
];

fn weapon_viewmodel_recipe(
    weapon: WeaponId,
) -> ([f32; 3], [f32; 3], f32, f32, f32, &'static [VmPartSpec]) {
    match weapon {
        WeaponId::Rifle => ([0.19, -0.19, -0.42], [0.075, -0.125, -0.35], 0.014, -0.66, 0.10, RIFLE_PARTS),
        WeaponId::Awp => ([0.20, -0.20, -0.46], [0.08, -0.14, -0.40], 0.018, -0.81, 0.16, AWP_PARTS),
        WeaponId::Scout => ([0.185, -0.185, -0.44], [0.075, -0.132, -0.38], 0.014, -0.73, 0.11, SCOUT_PARTS),
        WeaponId::Karambit => ([0.175, -0.165, -0.31], [0.175, -0.165, -0.31], 0.0, -0.26, 0.0, &[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_size_resize_disables_surface_and_restore_reenables() {
        let mut guard = SurfaceGuardState::new(1280, 720);
        assert!(guard.can_render(Some(false)));

        // Minimizing emits 0x0 resize; must NOT trigger configure
        assert!(!guard.on_resize(0, 0));
        assert!(!guard.is_surface_configured);
        assert!(!guard.can_render(Some(true)));
        assert!(!guard.can_render(Some(false)));

        // Zero width with non-zero height must still be blocked
        assert!(!guard.on_resize(0, 720));
        assert!(!guard.can_render(None));

        // Restoring window to non-zero size re-enables surface configuration
        assert!(guard.on_resize(1920, 1080));
        assert!(guard.is_surface_configured);
        assert!(guard.can_render(Some(false)));
        assert!(!guard.can_render(Some(true)));
    }

    #[test]
    fn viewmodel_builds_all_four_weapons_and_hides_when_scoped() {
        let mut batch = SceneBatch::new();
        let initial_box_cap = batch.vm_box_instances.capacity();
        let initial_cyl_cap = batch.vm_cyl_instances.capacity();
        let initial_kar_cap = batch.vm_karambit_instances.capacity();

        for weapon in WeaponId::ALL {
            for left_handed in [false, true] {
                let pose = ViewmodelPose {
                    weapon,
                    hidden: false,
                    show_muzzle_flash: !weapon.is_melee(),
                    recoil_kick_z: 0.04,
                    recoil_pitch_rad: 0.05,
                    sway_x: 0.0,
                    sway_y: 0.0,
                    strafe_roll_rad: 0.0,
                    ads_blend: 0.0,
                    draw_offset_y: 0.0,
                    draw_pitch_rad: 0.0,
                    reload_t: 0.0,
                    reload_tilt_roll_rad: 0.0,
                    reload_tilt_pitch_rad: 0.0,
                    reload_drop_y: 0.0,
                    mag_offset: Vec3::ZERO,
                    bolt_offset_z: 0.0,
                    bolt_roll_rad: 0.0,
                    bolt_handle_rot_rad: 0.0,
                    karambit_pullout_t: 0.6,
                    karambit_slash_t: 0.3,
                    cyl_swing_x: 0.0,
                };
                batch.populate_viewmodel(pose, true, left_handed);
                let total = batch.vm_box_instances.len()
                    + batch.vm_cyl_instances.len()
                    + batch.vm_karambit_instances.len();
                if weapon == WeaponId::Karambit {
                    assert_eq!(batch.vm_karambit_instances.len(), 3);
                } else {
                    assert!(total >= 12, "weapon {:?} should build procedural geometry", weapon);
                }
                for inst in batch
                    .vm_box_instances
                    .iter()
                    .chain(batch.vm_cyl_instances.iter())
                    .chain(batch.vm_karambit_instances.iter())
                {
                    let m = Mat4::from_cols_array_2d(&inst.model);
                    assert!(m.determinant() > 0.0, "positive scale preserves CCW winding");
                }
            }
        }

        // Hidden via settings or AWP scope emits 0 viewmodel instances
        let scoped = ViewmodelPose {
            weapon: WeaponId::Awp,
            hidden: true,
            show_muzzle_flash: false,
            recoil_kick_z: 0.0,
            recoil_pitch_rad: 0.0,
            sway_x: 0.0,
            sway_y: 0.0,
            strafe_roll_rad: 0.0,
            ads_blend: 1.0,
            draw_offset_y: 0.0,
            draw_pitch_rad: 0.0,
            reload_t: 0.0,
            reload_tilt_roll_rad: 0.0,
            reload_tilt_pitch_rad: 0.0,
            reload_drop_y: 0.0,
            mag_offset: Vec3::ZERO,
            bolt_offset_z: 0.0,
            bolt_roll_rad: 0.0,
            bolt_handle_rot_rad: 0.0,
            karambit_pullout_t: 0.0,
            karambit_slash_t: 0.0,
            cyl_swing_x: 0.0,
        };
        batch.populate_viewmodel(scoped, true, false);
        assert!(
            batch.vm_box_instances.is_empty()
                && batch.vm_cyl_instances.is_empty()
                && batch.vm_karambit_instances.is_empty()
        );

        batch.populate_viewmodel(
            ViewmodelPose {
                hidden: false,
                ..scoped
            },
            false,
            false,
        );
        assert!(
            batch.vm_box_instances.is_empty()
                && batch.vm_cyl_instances.is_empty()
                && batch.vm_karambit_instances.is_empty()
        );

        assert_eq!(batch.vm_box_instances.capacity(), initial_box_cap);
        assert_eq!(batch.vm_cyl_instances.capacity(), initial_cyl_cap);
        assert_eq!(batch.vm_karambit_instances.capacity(), initial_kar_cap);
    }
}
