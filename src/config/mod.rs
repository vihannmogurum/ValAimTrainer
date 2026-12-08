use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Typed errors produced when loading or validating [`GameConfig`].
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read game config file '{path}': {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse game config JSON: {0}")]
    Parse(#[from] serde_json::Error),

    #[error("invalid game config constant '{field}': {reason}")]
    Validation { field: &'static str, reason: String },
}

/// Every VALORANT gameplay constant carries its numeric value, unit, citation URL, and verification flag.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitedValue {
    pub value: f64,
    pub unit: String,
    pub source_url: String,
    pub verified: bool,
}

impl CitedValue {
    /// Returns the constant as `f32` for simulation and rendering math.
    #[must_use]
    pub fn as_f32(&self) -> f32 {
        self.value as f32
    }

    fn validate_positive(&self, field: &'static str) -> Result<(), ConfigError> {
        if !self.value.is_finite() || self.value <= 0.0 {
            return Err(ConfigError::Validation {
                field,
                reason: format!("expected positive finite number, got {}", self.value),
            });
        }
        self.validate_metadata(field)
    }

    fn validate_non_negative(&self, field: &'static str) -> Result<(), ConfigError> {
        if !self.value.is_finite() || self.value < 0.0 {
            return Err(ConfigError::Validation {
                field,
                reason: format!("expected non-negative finite number, got {}", self.value),
            });
        }
        self.validate_metadata(field)
    }

    fn validate_finite(&self, field: &'static str) -> Result<(), ConfigError> {
        if !self.value.is_finite() {
            return Err(ConfigError::Validation {
                field,
                reason: format!("expected finite number, got {}", self.value),
            });
        }
        self.validate_metadata(field)
    }

    fn validate_metadata(&self, field: &'static str) -> Result<(), ConfigError> {
        if self.unit.trim().is_empty() {
            return Err(ConfigError::Validation {
                field,
                reason: "unit must not be empty".to_owned(),
            });
        }
        if self.source_url.trim().is_empty() {
            return Err(ConfigError::Validation {
                field,
                reason: "source_url must not be empty".to_owned(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraConfig {
    pub yaw_deg_per_count: CitedValue,
    pub pitch_deg_per_count: CitedValue,
    pub pitch_clamp_deg: CitedValue,
    pub base_hfov_deg: CitedValue,
    pub reference_aspect_ratio: CitedValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationConfig {
    pub tick_rate_hz: CitedValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    pub standing_height_m: CitedValue,
    pub standing_eye_height_m: CitedValue,
    pub crouch_height_m: CitedValue,
    pub crouch_eye_height_m: CitedValue,
    pub collision_radius_m: CitedValue,
    pub head_center_height_m: CitedValue,
    pub head_radius_m: CitedValue,
    pub head_visual_radius_m: CitedValue,
    pub neck_center_height_m: CitedValue,
    pub neck_radius_m: CitedValue,
    pub torso_bottom_m: CitedValue,
    pub torso_top_m: CitedValue,
    pub torso_radius_m: CitedValue,
    pub leg_top_m: CitedValue,
    pub leg_bottom_m: CitedValue,
    pub leg_radius_m: CitedValue,
    pub arm_radius_m: CitedValue,
    pub crouch_head_offset_m: CitedValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MovementConfig {
    pub knife_run_speed_mps: CitedValue,
    pub walk_speed_ratio_of_run: CitedValue,
    pub crouch_speed_ratio_of_run: CitedValue,
    pub deadzone_speed_ratio: CitedValue,
    pub gravity_mps2: CitedValue,
    pub jump_velocity_mps: CitedValue,
    pub ground_accel_per_sec: CitedValue,
    pub friction_decay_per_sec: CitedValue,
    pub release_brake_per_sec: CitedValue,
    pub counter_strafe_extra_brake_per_sec: CitedValue,
    pub air_accel_mps2: CitedValue,
    pub tagging_slow_percent: CitedValue,
    pub tagging_duration_sec: CitedValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DamageRangeConfig {
    pub range_start_m: CitedValue,
    pub range_end_m: CitedValue,
    pub head_damage: CitedValue,
    pub body_damage: CitedValue,
    pub leg_damage: CitedValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponConfig {
    pub fire_rate_rps: CitedValue,
    pub ads_fire_rate_rps: CitedValue,
    pub magazine_size: CitedValue,
    pub run_speed_multiplier: CitedValue,
    pub ads_run_speed_multiplier: CitedValue,
    pub equip_time_sec: CitedValue,
    pub reload_time_sec: CitedValue,
    pub first_shot_inaccuracy_deg: CitedValue,
    pub ads_first_shot_inaccuracy_deg: CitedValue,
    pub crouch_spread_multiplier: CitedValue,
    pub zoom_factor: CitedValue,
    pub secondary_zoom_factor: CitedValue,
    pub recoil_recovery_sec: CitedValue,
    pub firing_error_per_shot_deg: CitedValue,
    pub max_firing_error_deg: CitedValue,
    pub move_inaccuracy_max_deg: CitedValue,
    pub deadzone_speed_ratio: CitedValue,
    pub crouch_move_error_deg: CitedValue,
    pub walk_error_deg: CitedValue,
    pub run_error_deg: CitedValue,
    pub air_error_deg: CitedValue,
    pub recoil_pitch_kick_deg: CitedValue,
    pub damage_ranges: Vec<DamageRangeConfig>,
}

impl WeaponConfig {
    fn validate(&self, prefix: &'static str) -> Result<(), ConfigError> {
        self.fire_rate_rps.validate_positive(prefix)?;
        self.ads_fire_rate_rps.validate_positive(prefix)?;
        self.magazine_size.validate_positive(prefix)?;
        self.run_speed_multiplier.validate_positive(prefix)?;
        self.ads_run_speed_multiplier.validate_positive(prefix)?;
        self.equip_time_sec.validate_positive(prefix)?;
        self.reload_time_sec.validate_positive(prefix)?;
        self.first_shot_inaccuracy_deg
            .validate_non_negative(prefix)?;
        self.ads_first_shot_inaccuracy_deg
            .validate_non_negative(prefix)?;
        self.crouch_spread_multiplier.validate_positive(prefix)?;
        self.zoom_factor.validate_positive(prefix)?;
        self.secondary_zoom_factor.validate_positive(prefix)?;
        self.recoil_recovery_sec.validate_positive(prefix)?;
        self.firing_error_per_shot_deg
            .validate_non_negative(prefix)?;
        self.max_firing_error_deg.validate_non_negative(prefix)?;
        self.move_inaccuracy_max_deg.validate_non_negative(prefix)?;
        self.deadzone_speed_ratio.validate_positive(prefix)?;
        self.crouch_move_error_deg.validate_non_negative(prefix)?;
        self.walk_error_deg.validate_non_negative(prefix)?;
        self.run_error_deg.validate_non_negative(prefix)?;
        self.air_error_deg.validate_non_negative(prefix)?;
        self.recoil_pitch_kick_deg.validate_non_negative(prefix)?;
        if self.damage_ranges.is_empty() {
            return Err(ConfigError::Validation {
                field: prefix,
                reason: "damage_ranges must not be empty".to_owned(),
            });
        }
        for band in &self.damage_ranges {
            band.range_start_m.validate_non_negative(prefix)?;
            band.range_end_m.validate_positive(prefix)?;
            band.head_damage.validate_positive(prefix)?;
            band.body_damage.validate_positive(prefix)?;
            band.leg_damage.validate_positive(prefix)?;
            if band.range_end_m.value <= band.range_start_m.value {
                return Err(ConfigError::Validation {
                    field: prefix,
                    reason: "damage range end must exceed start".to_owned(),
                });
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponsConfig {
    pub rifle: WeaponConfig,
    pub awp: WeaponConfig,
    pub scout: WeaponConfig,
    pub karambit: WeaponConfig,
}

/// Complete single-source-of-truth configuration loaded from `config/game_config.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameConfig {
    pub schema_version: u32,
    pub camera: CameraConfig,
    pub simulation: SimulationConfig,
    pub agent: AgentConfig,
    pub movement: MovementConfig,
    pub weapons: WeaponsConfig,
}

impl GameConfig {
    /// Loads and validates `GameConfig` from disk.
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path_ref = path.as_ref();
        let contents = fs::read_to_string(path_ref).map_err(|source| ConfigError::Io {
            path: path_ref.display().to_string(),
            source,
        })?;
        let config: Self = serde_json::from_str(&contents)?;
        config.validate()?;
        Ok(config)
    }

    /// Validates that all required constants are finite, properly bounded, and cited.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema_version == 0 {
            return Err(ConfigError::Validation {
                field: "schema_version",
                reason: "schema_version must be >= 1".to_owned(),
            });
        }

        self.camera
            .yaw_deg_per_count
            .validate_positive("camera.yaw_deg_per_count")?;
        self.camera
            .pitch_deg_per_count
            .validate_positive("camera.pitch_deg_per_count")?;
        self.camera
            .pitch_clamp_deg
            .validate_positive("camera.pitch_clamp_deg")?;
        self.camera
            .base_hfov_deg
            .validate_positive("camera.base_hfov_deg")?;
        self.camera
            .reference_aspect_ratio
            .validate_positive("camera.reference_aspect_ratio")?;

        self.simulation
            .tick_rate_hz
            .validate_positive("simulation.tick_rate_hz")?;

        self.agent
            .standing_height_m
            .validate_positive("agent.standing_height_m")?;
        self.agent
            .standing_eye_height_m
            .validate_positive("agent.standing_eye_height_m")?;
        self.agent
            .crouch_height_m
            .validate_positive("agent.crouch_height_m")?;
        self.agent
            .crouch_eye_height_m
            .validate_positive("agent.crouch_eye_height_m")?;
        self.agent
            .collision_radius_m
            .validate_positive("agent.collision_radius_m")?;
        self.agent
            .head_center_height_m
            .validate_positive("agent.head_center_height_m")?;
        self.agent
            .head_radius_m
            .validate_positive("agent.head_radius_m")?;
        self.agent
            .head_visual_radius_m
            .validate_positive("agent.head_visual_radius_m")?;
        self.agent
            .neck_center_height_m
            .validate_positive("agent.neck_center_height_m")?;
        self.agent
            .neck_radius_m
            .validate_positive("agent.neck_radius_m")?;
        self.agent
            .torso_bottom_m
            .validate_non_negative("agent.torso_bottom_m")?;
        self.agent
            .torso_top_m
            .validate_positive("agent.torso_top_m")?;
        self.agent
            .torso_radius_m
            .validate_positive("agent.torso_radius_m")?;
        self.agent.leg_top_m.validate_positive("agent.leg_top_m")?;
        self.agent
            .leg_bottom_m
            .validate_non_negative("agent.leg_bottom_m")?;
        self.agent
            .leg_radius_m
            .validate_positive("agent.leg_radius_m")?;
        self.agent
            .arm_radius_m
            .validate_positive("agent.arm_radius_m")?;
        self.agent
            .crouch_head_offset_m
            .validate_finite("agent.crouch_head_offset_m")?;

        self.movement
            .knife_run_speed_mps
            .validate_positive("movement.knife_run_speed_mps")?;
        self.movement
            .walk_speed_ratio_of_run
            .validate_positive("movement.walk_speed_ratio_of_run")?;
        self.movement
            .crouch_speed_ratio_of_run
            .validate_positive("movement.crouch_speed_ratio_of_run")?;
        self.movement
            .deadzone_speed_ratio
            .validate_positive("movement.deadzone_speed_ratio")?;
        self.movement
            .gravity_mps2
            .validate_positive("movement.gravity_mps2")?;
        self.movement
            .jump_velocity_mps
            .validate_positive("movement.jump_velocity_mps")?;
        self.movement
            .ground_accel_per_sec
            .validate_positive("movement.ground_accel_per_sec")?;
        self.movement
            .friction_decay_per_sec
            .validate_non_negative("movement.friction_decay_per_sec")?;
        self.movement
            .release_brake_per_sec
            .validate_positive("movement.release_brake_per_sec")?;
        self.movement
            .counter_strafe_extra_brake_per_sec
            .validate_non_negative("movement.counter_strafe_extra_brake_per_sec")?;
        self.movement
            .air_accel_mps2
            .validate_non_negative("movement.air_accel_mps2")?;
        self.movement
            .tagging_slow_percent
            .validate_non_negative("movement.tagging_slow_percent")?;
        self.movement
            .tagging_duration_sec
            .validate_positive("movement.tagging_duration_sec")?;

        self.weapons.rifle.validate("weapons.rifle")?;
        self.weapons.awp.validate("weapons.awp")?;
        self.weapons.scout.validate("weapons.scout")?;
        self.weapons.karambit.validate("weapons.karambit")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_validates_repo_game_config() {
        let cfg = GameConfig::load_from_file("config/game_config.json");
        assert!(cfg.is_ok(), "config load failed: {cfg:?}");
    }

    #[test]
    fn invalid_json_returns_typed_error_without_panic() {
        let parsed: Result<GameConfig, _> = serde_json::from_str("{invalid json");
        assert!(parsed.is_err());
    }
}
