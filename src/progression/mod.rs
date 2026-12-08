use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use thiserror::Error;

use crate::analytics::PostRunReport;
use crate::sim::bot_ai::{BotMovementMode, RankTierBand};
use crate::sim::scenarios::{DrillGoal, DrillKind};
use crate::sim::weapons::WeaponId;

pub const RANK_NAMES: [&str; 25] = [
    "Iron 1",
    "Iron 2",
    "Iron 3",
    "Bronze 1",
    "Bronze 2",
    "Bronze 3",
    "Silver 1",
    "Silver 2",
    "Silver 3",
    "Gold 1",
    "Gold 2",
    "Gold 3",
    "Platinum 1",
    "Platinum 2",
    "Platinum 3",
    "Diamond 1",
    "Diamond 2",
    "Diamond 3",
    "Ascendant 1",
    "Ascendant 2",
    "Ascendant 3",
    "Immortal 1",
    "Immortal 2",
    "Immortal 3",
    "Radiant",
];

#[derive(Debug, Error)]
pub enum ProgressionError {
    #[error("SQLite database error: {0}")]
    Sql(#[from] rusqlite::Error),

    #[error("failed to initialize progression directory: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct PlayerProfile {
    pub id: i64,
    pub name: String,
    pub calibrated: bool,
    pub rank_index: u8,
    pub rr: u8,
    pub level: u32,
    pub total_xp: u32,
    pub jiggle_scale: f32,
    pub counter_boost: f32,
    pub pending_trial_target_rank: Option<u8>,
}

impl PlayerProfile {
    #[must_use]
    pub fn rank_name(&self) -> &'static str {
        RANK_NAMES
            .get(usize::from(self.rank_index))
            .copied()
            .unwrap_or("Iron 1")
    }

    #[must_use]
    pub fn tier_band(&self) -> RankTierBand {
        match self.rank_index {
            0..=5 => RankTierBand::IronBronze,
            6..=11 => RankTierBand::SilverGold,
            12..=17 => RankTierBand::PlatDiamond,
            18..=23 => RankTierBand::AscendantImmortal,
            _ => RankTierBand::Radiant,
        }
    }

    #[must_use]
    pub fn xp_for_next_level(level: u32) -> u32 {
        200 + level * 110
    }
}

/// Hard pass thresholds for Promotion Trials when crossing major rank boundaries.
#[derive(Debug, Clone, Copy)]
pub struct PromotionTrialGate {
    pub target_rank_index: u8,
    pub min_hs_pct: f32,
    pub max_move_err_pct: f32,
    pub max_median_ttk_ms: f32,
}

impl PromotionTrialGate {
    #[must_use]
    pub fn for_target_rank(target_rank_index: u8) -> Self {
        match target_rank_index {
            0..=5 => Self {
                target_rank_index,
                min_hs_pct: 22.0,
                max_move_err_pct: 26.0,
                max_median_ttk_ms: 780.0,
            },
            6..=11 => Self {
                target_rank_index,
                min_hs_pct: 32.0,
                max_move_err_pct: 18.0,
                max_median_ttk_ms: 620.0,
            },
            12..=17 => Self {
                target_rank_index,
                min_hs_pct: 42.0,
                max_move_err_pct: 12.0,
                max_median_ttk_ms: 480.0,
            },
            18..=23 => Self {
                target_rank_index,
                min_hs_pct: 52.0,
                max_move_err_pct: 8.0,
                max_median_ttk_ms: 380.0,
            },
            _ => Self {
                target_rank_index: 24,
                min_hs_pct: 60.0,
                max_move_err_pct: 5.0,
                max_median_ttk_ms: 310.0,
            },
        }
    }

    #[must_use]
    pub fn evaluate(&self, hs_pct: f32, move_err_pct: f32, median_ttk_ms: f32) -> bool {
        let ttk_ok = median_ttk_ms > 1.0 && median_ttk_ms <= self.max_median_ttk_ms;
        hs_pct >= self.min_hs_pct && move_err_pct <= self.max_move_err_pct && ttk_ok
    }
}

#[derive(Debug, Clone)]
pub struct RunHistoryEntry {
    pub id: i64,
    pub drill_kind: String,
    pub goal_key: String,
    pub bot_mode: String,
    pub weapon: String,
    pub score: i32,
    pub accuracy_pct: f32,
    pub hs_pct: f32,
    pub kps: f32,
    pub deadzone_pct: f32,
    pub rr_delta: i32,
}

#[derive(Debug, Clone)]
pub struct ModePersonalBest {
    pub drill_kind: String,
    pub goal_key: String,
    pub bot_mode: String,
    pub best_score: i32,
    pub best_accuracy_pct: f32,
    pub best_kps: f32,
}

#[derive(Debug, Clone, Default)]
pub struct CareerOverview {
    pub personal_bests: Vec<ModePersonalBest>,
    pub pillar_averages: [f32; 5],
    pub recent_runs: Vec<RunHistoryEntry>,
}

/// Parameters for persisting a completed scored/unranked drill run into progression.
#[derive(Debug, Clone, Copy)]
pub struct RunRecordSpec {
    pub drill: DrillKind,
    pub goal: DrillGoal,
    pub bot_mode: BotMovementMode,
    pub weapon: WeaponId,
}

#[derive(Debug, Clone)]
pub struct WeaponMasteryInfo {
    pub weapon: String,
    pub level: u32,
    pub xp: u32,
}

/// Persistent SQLite store handling Calibration, Mastery XP, RR, Promotion Trials & Adaptive Tuning.
pub struct ProgressionDb {
    conn: Connection,
}

impl ProgressionDb {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ProgressionError> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path_ref)?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, ProgressionError> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), ProgressionError> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS profiles (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                calibrated INTEGER NOT NULL DEFAULT 0,
                rank_index INTEGER NOT NULL DEFAULT 0,
                rr INTEGER NOT NULL DEFAULT 50,
                level INTEGER NOT NULL DEFAULT 1,
                total_xp INTEGER NOT NULL DEFAULT 0,
                jiggle_scale REAL NOT NULL DEFAULT 1.0,
                counter_boost REAL NOT NULL DEFAULT 0.0,
                pending_trial_target_rank INTEGER
            );
            CREATE TABLE IF NOT EXISTS runs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                profile_id INTEGER NOT NULL,
                drill_kind TEXT NOT NULL,
                goal_key TEXT NOT NULL DEFAULT 'endless',
                bot_mode TEXT NOT NULL DEFAULT 'Peeks',
                weapon TEXT NOT NULL,
                tier TEXT NOT NULL,
                score INTEGER NOT NULL,
                accuracy_pct REAL NOT NULL,
                first_bullet_hs_pct REAL NOT NULL,
                hs_pct REAL NOT NULL,
                kps REAL NOT NULL,
                mean_ttk_ms REAL NOT NULL,
                deadzone_pct REAL NOT NULL,
                path_efficiency_pct REAL NOT NULL,
                rr_delta INTEGER NOT NULL,
                xp_gained INTEGER NOT NULL,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY(profile_id) REFERENCES profiles(id)
            );
            CREATE TABLE IF NOT EXISTS pillar_scores (
                profile_id INTEGER NOT NULL,
                pillar_name TEXT NOT NULL,
                rolling_score REAL NOT NULL,
                PRIMARY KEY(profile_id, pillar_name),
                FOREIGN KEY(profile_id) REFERENCES profiles(id)
            );
            CREATE TABLE IF NOT EXISTS mastery (
                profile_id INTEGER NOT NULL,
                weapon TEXT NOT NULL,
                xp INTEGER NOT NULL DEFAULT 0,
                level INTEGER NOT NULL DEFAULT 1,
                PRIMARY KEY(profile_id, weapon),
                FOREIGN KEY(profile_id) REFERENCES profiles(id)
            );
            CREATE TABLE IF NOT EXISTS trials (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                profile_id INTEGER NOT NULL,
                target_rank_index INTEGER NOT NULL,
                passed INTEGER NOT NULL,
                hs_pct REAL NOT NULL,
                move_err_pct REAL NOT NULL,
                median_ttk_ms REAL NOT NULL,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY(profile_id) REFERENCES profiles(id)
            );
            ",
        )?;
        // Idempotent column migration for databases created before v3
        let mut stmt = self.conn.prepare("PRAGMA table_info(runs)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        if !cols.iter().any(|c| c == "goal_key") {
            self.conn.execute(
                "ALTER TABLE runs ADD COLUMN goal_key TEXT NOT NULL DEFAULT 'endless'",
                [],
            )?;
        }
        if !cols.iter().any(|c| c == "bot_mode") {
            self.conn.execute(
                "ALTER TABLE runs ADD COLUMN bot_mode TEXT NOT NULL DEFAULT 'Peeks'",
                [],
            )?;
        }

        // Safely migrate legacy weapon names ("Vandal"|"Phantom"|"Sheriff" -> "Rifle", "Operator" -> "AWP")
        self.conn.execute(
            "UPDATE runs SET weapon = 'Rifle' WHERE weapon IN ('Vandal', 'Phantom', 'Sheriff', 'rifle')",
            [],
        )?;
        self.conn.execute(
            "UPDATE runs SET weapon = 'AWP' WHERE weapon IN ('Operator', 'operator', 'awp')",
            [],
        )?;
        self.conn.execute(
            "UPDATE runs SET weapon = 'Scout' WHERE weapon IN ('scout', 'Marshal')",
            [],
        )?;

        let legacy_mastery: Vec<(i64, String, u32, u32)> = {
            let mut m_stmt = self.conn.prepare(
                "SELECT profile_id, weapon, xp, level FROM mastery
                 WHERE weapon IN ('Vandal', 'Phantom', 'Sheriff', 'Operator', 'rifle', 'awp', 'scout', 'Marshal')",
            )?;
            let mapped = m_stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?.max(0) as u32,
                    r.get::<_, i64>(3)?.max(1) as u32,
                ))
            })?;
            mapped.collect::<Result<Vec<_>, _>>()?
        };
        if !legacy_mastery.is_empty() {
            for (profile_id, raw_wpn, xp, level) in legacy_mastery {
                let target_wpn = WeaponId::from_db_str(&raw_wpn).unwrap_or(WeaponId::Rifle);
                let mut total_legacy_xp = xp;
                for lvl in 1..level.min(100) {
                    total_legacy_xp =
                        total_legacy_xp.saturating_add(PlayerProfile::xp_for_next_level(lvl));
                }
                self.add_weapon_xp(profile_id, target_wpn, total_legacy_xp)?;
            }
            self.conn.execute(
                "DELETE FROM mastery
                 WHERE weapon IN ('Vandal', 'Phantom', 'Sheriff', 'Operator', 'rifle', 'awp', 'scout', 'Marshal')",
                [],
            )?;
        }

        Ok(())
    }

    pub fn load_or_create_default_profile(&self) -> Result<PlayerProfile, ProgressionError> {
        let existing: Option<PlayerProfile> = self
            .conn
            .query_row(
                "SELECT id, name, calibrated, rank_index, rr, level, total_xp, jiggle_scale, counter_boost, pending_trial_target_rank
                 FROM profiles WHERE name = 'Default' LIMIT 1",
                [],
                |row| {
                    Ok(PlayerProfile {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        calibrated: row.get::<_, i64>(2)? != 0,
                        rank_index: (row.get::<_, i64>(3)?).clamp(0, 24) as u8,
                        rr: (row.get::<_, i64>(4)?).clamp(0, 100) as u8,
                        level: (row.get::<_, i64>(5)?).max(1) as u32,
                        total_xp: (row.get::<_, i64>(6)?).max(0) as u32,
                        jiggle_scale: row.get::<_, f64>(7)? as f32,
                        counter_boost: row.get::<_, f64>(8)? as f32,
                        pending_trial_target_rank: row
                            .get::<_, Option<i64>>(9)?
                            .map(|v| v.clamp(0, 24) as u8),
                    })
                },
            )
            .optional()?;

        if let Some(profile) = existing {
            return Ok(profile);
        }

        self.conn.execute(
            "INSERT INTO profiles (name, calibrated, rank_index, rr, level, total_xp, jiggle_scale, counter_boost)
             VALUES ('Default', 0, 6, 50, 1, 0, 1.0, 0.0)",
            [],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(PlayerProfile {
            id,
            name: "Default".to_owned(),
            calibrated: false,
            rank_index: 6,
            rr: 50,
            level: 1,
            total_xp: 0,
            jiggle_scale: 1.0,
            counter_boost: 0.0,
            pending_trial_target_rank: None,
        })
    }

    pub fn personal_best_for_mode(
        &self,
        profile_id: i64,
        drill: DrillKind,
        goal: DrillGoal,
        bot_mode: BotMovementMode,
    ) -> Result<Option<ModePersonalBest>, ProgressionError> {
        let best = self
            .conn
            .query_row(
                "SELECT drill_kind, goal_key, bot_mode, score, accuracy_pct, kps
                 FROM runs
                 WHERE profile_id = ?1 AND drill_kind = ?2 AND goal_key = ?3 AND bot_mode = ?4
                 ORDER BY score DESC LIMIT 1",
                params![profile_id, drill.key_id(), goal.key_id(), bot_mode.label()],
                |row| {
                    Ok(ModePersonalBest {
                        drill_kind: row.get(0)?,
                        goal_key: row.get(1)?,
                        bot_mode: row.get(2)?,
                        best_score: row.get::<_, i64>(3)? as i32,
                        best_accuracy_pct: row.get::<_, f64>(4)? as f32,
                        best_kps: row.get::<_, f64>(5)? as f32,
                    })
                },
            )
            .optional()?;
        Ok(best)
    }

    /// Returns cached best scores `[AngleHold, AngleClear, DeadzoneStrafe, MicroAdjust, Gridshot, FreeRange]`
    /// for the active `DrillGoal`, avoiding any SQLite queries in UI render loops.
    pub fn best_scores_all_drills(
        &self,
        profile_id: i64,
        goal: DrillGoal,
    ) -> Result<[Option<i32>; 6], ProgressionError> {
        let mut out = [None; 6];
        for (idx, drill) in DrillKind::ALL.iter().enumerate() {
            out[idx] = self
                .conn
                .query_row(
                    "SELECT MAX(score) FROM runs WHERE profile_id = ?1 AND drill_kind = ?2 AND goal_key = ?3",
                    params![profile_id, drill.key_id(), goal.key_id()],
                    |row| row.get::<_, Option<i64>>(0),
                )?
                .map(|v| v as i32);
        }
        Ok(out)
    }

    pub fn career_overview(&self, profile_id: i64) -> Result<CareerOverview, ProgressionError> {
        let mut pb_stmt = self.conn.prepare(
            "SELECT drill_kind, goal_key, bot_mode, MAX(score), MAX(accuracy_pct), MAX(kps)
             FROM runs
             WHERE profile_id = ?1
             GROUP BY drill_kind, goal_key, bot_mode
             ORDER BY MAX(score) DESC",
        )?;
        let personal_bests = pb_stmt
            .query_map(params![profile_id], |r| {
                Ok(ModePersonalBest {
                    drill_kind: r.get(0)?,
                    goal_key: r.get(1)?,
                    bot_mode: r.get(2)?,
                    best_score: r.get::<_, i64>(3)? as i32,
                    best_accuracy_pct: r.get::<_, f64>(4)? as f32,
                    best_kps: r.get::<_, f64>(5)? as f32,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let pillar_names = [
            "First-Bullet HS%",
            "Micro-Flick Precision",
            "Deadzone Discipline",
            "Peek Reaction TTK",
            "Path Efficiency",
        ];
        let mut pillar_averages = [0.0_f32; 5];
        for (idx, name) in pillar_names.iter().enumerate() {
            let val: Option<f64> = self
                .conn
                .query_row(
                    "SELECT rolling_score FROM pillar_scores WHERE profile_id = ?1 AND pillar_name = ?2",
                    params![profile_id, name],
                    |r| r.get(0),
                )
                .optional()?;
            pillar_averages[idx] = val.unwrap_or(0.0) as f32;
        }
        let recent_runs = self.recent_runs(profile_id, 20)?;
        Ok(CareerOverview {
            personal_bests,
            pillar_averages,
            recent_runs,
        })
    }

    pub fn personal_best_for_drill(
        &self,
        profile_id: i64,
        drill: DrillKind,
    ) -> Result<Option<i32>, ProgressionError> {
        let pb = self
            .conn
            .query_row(
                "SELECT MAX(score) FROM runs WHERE profile_id = ?1 AND drill_kind = ?2",
                params![profile_id, drill.key_id()],
                |row| row.get::<_, Option<i64>>(0),
            )?
            .map(|v| v as i32);
        Ok(pb)
    }

    /// Computes initial rank & level from the 3-stage Placement Calibration composite.
    pub fn apply_calibration_result(
        &self,
        profile: &mut PlayerProfile,
        composite_pillar_score: f32,
    ) -> Result<(), ProgressionError> {
        let clamped = composite_pillar_score.clamp(0.0, 100.0);
        // Map 0..100 composite onto Iron 1 (0) through Diamond 1 (15)
        let placed_rank = ((clamped / 100.0) * 15.0).round().clamp(0.0, 15.0) as u8;
        profile.calibrated = true;
        profile.rank_index = placed_rank;
        profile.rr = 50;
        profile.jiggle_scale = 1.0;
        profile.counter_boost = 0.0;
        profile.pending_trial_target_rank = None;

        self.save_profile(profile)?;
        Ok(())
    }

    /// Evaluates a completed 60-second Promotion Trial and updates rank or demotes RR cleanly.
    pub fn evaluate_promotion_trial(
        &self,
        profile: &mut PlayerProfile,
        report: &PostRunReport,
    ) -> Result<bool, ProgressionError> {
        let target_rank = profile
            .pending_trial_target_rank
            .unwrap_or_else(|| (profile.rank_index + 1).min(24));
        let gate = PromotionTrialGate::for_target_rank(target_rank);
        let passed = gate.evaluate(
            report.headshot_pct,
            report.moving_shot_pct,
            report.median_ttk_ms,
        );

        self.conn.execute(
            "INSERT INTO trials (profile_id, target_rank_index, passed, hs_pct, move_err_pct, median_ttk_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                profile.id,
                i64::from(target_rank),
                i64::from(passed),
                f64::from(report.headshot_pct),
                f64::from(report.moving_shot_pct),
                f64::from(report.median_ttk_ms),
            ],
        )?;

        if passed {
            profile.rank_index = target_rank;
            profile.rr = 25;
            profile.jiggle_scale = 1.0;
            profile.counter_boost = 0.0;
        } else {
            profile.rr = 75;
        }
        profile.pending_trial_target_rank = None;
        self.save_profile(profile)?;
        Ok(passed)
    }

    /// Records a scored or unranked drill run into SQLite, updating RR (`-15..=+30`), Mastery XP, & 5 Pillars.
    pub fn record_run(
        &self,
        profile: &mut PlayerProfile,
        drill: DrillKind,
        weapon: WeaponId,
        report: &mut PostRunReport,
    ) -> Result<(), ProgressionError> {
        self.record_scored_run(
            profile,
            RunRecordSpec {
                drill,
                goal: DrillGoal::Timed(60),
                bot_mode: drill.default_bot_movement_mode(),
                weapon,
            },
            report,
        )
    }

    /// Full v3 scored-run pipeline: PB delta per `(drill, goal, bot_mode)`, RR delta, XP & Pillars.
    pub fn record_scored_run(
        &self,
        profile: &mut PlayerProfile,
        spec: RunRecordSpec,
        report: &mut PostRunReport,
    ) -> Result<(), ProgressionError> {
        report.goal_label = spec.goal.label().to_owned();
        report.bot_mode_label = spec.bot_mode.label().to_owned();
        report.ranked_run = spec.goal.is_ranked();
        report.rr_before = profile.rr;

        let prev_pb = self
            .personal_best_for_mode(profile.id, spec.drill, spec.goal, spec.bot_mode)?
            .map_or(0, |b| b.best_score);
        report.pb_delta = report.score - prev_pb;

        let mut rr_delta = 0_i32;
        let mut xp_gained = 0_u32;

        if spec.goal.is_ranked() {
            // Quality-weighted XP: rewards clean deadzone first-bullet headshots, penalizes moving spray
            let quality_mult = (report.deadzone_discipline_pct / 100.0)
                * (0.45 + 0.90 * (report.first_bullet_hs_pct / 100.0));
            xp_gained = ((f32::from(report.kills as u16) * 24.0 * quality_mult)
                + f32::from(report.shots_hit as u16) * 1.5)
                .round()
                .clamp(5.0, 2500.0) as u32;

            // Composite 5-pillar RR evaluation in [-15, +30] vs current rank tier benchmark
            let pillar_avg = report.pillar_scores.iter().sum::<f32>() / 5.0;
            let expected_score = 32.0 + f32::from(profile.rank_index) * 2.35;
            let raw_rr_delta = ((pillar_avg - expected_score) * 0.85).round() as i32;
            rr_delta = raw_rr_delta.clamp(-15, 30);

            let new_rr_signed = i32::from(profile.rr) + rr_delta;
            if new_rr_signed >= 100 {
                let next_rank = (profile.rank_index + 1).min(24);
                if next_rank > profile.rank_index && (next_rank.is_multiple_of(3) || next_rank == 24) {
                    profile.rr = 99;
                    profile.pending_trial_target_rank = Some(next_rank);
                } else if next_rank > profile.rank_index {
                    profile.rank_index = next_rank;
                    profile.rr = (new_rr_signed - 100).clamp(10, 99) as u8;
                    profile.jiggle_scale = 1.0;
                    profile.counter_boost = 0.0;
                } else {
                    profile.rr = 100;
                }
            } else if new_rr_signed < 0 {
                if profile.rank_index > 0 {
                    profile.rank_index -= 1;
                    profile.rr = (100 + new_rr_signed).clamp(20, 85) as u8;
                } else {
                    profile.rr = 0;
                }
            } else {
                profile.rr = new_rr_signed as u8;
            }

            profile.total_xp = profile.total_xp.saturating_add(xp_gained);
            while profile.level < 100 && profile.total_xp >= PlayerProfile::xp_for_next_level(profile.level) {
                profile.total_xp -= PlayerProfile::xp_for_next_level(profile.level);
                profile.level += 1;
            }

            self.add_weapon_xp(profile.id, spec.weapon, xp_gained)?;

            let pillar_names = [
                "First-Bullet HS%",
                "Micro-Flick Precision",
                "Deadzone Discipline",
                "Peek Reaction TTK",
                "Path Efficiency",
            ];
            for (name, &val) in pillar_names.iter().zip(&report.pillar_scores) {
                self.conn.execute(
                    "INSERT INTO pillar_scores (profile_id, pillar_name, rolling_score)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(profile_id, pillar_name) DO UPDATE SET
                       rolling_score = pillar_scores.rolling_score * 0.65 + excluded.rolling_score * 0.35",
                    params![profile.id, name, f64::from(val)],
                )?;
            }
        }

        report.rr_after = profile.rr;
        report.rr_delta = rr_delta;
        report.xp_gained = xp_gained;

        // Insert run row tagged with goal_key & bot_mode
        self.conn.execute(
            "INSERT INTO runs (
                profile_id, drill_kind, goal_key, bot_mode, weapon, tier, score, accuracy_pct,
                first_bullet_hs_pct, hs_pct, kps, mean_ttk_ms, deadzone_pct,
                path_efficiency_pct, rr_delta, xp_gained
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                profile.id,
                spec.drill.key_id(),
                spec.goal.key_id(),
                spec.bot_mode.label(),
                spec.weapon.name(),
                profile.tier_band().label(),
                report.score,
                f64::from(report.overall_accuracy_pct),
                f64::from(report.first_bullet_hs_pct),
                f64::from(report.headshot_pct),
                f64::from(report.kps),
                f64::from(report.median_ttk_ms),
                f64::from(report.deadzone_discipline_pct),
                f64::from(report.path_efficiency_pct),
                rr_delta,
                i64::from(xp_gained),
            ],
        )?;

        if spec.goal.is_ranked() {
            self.update_micro_adaptive_tuning(profile)?;
            self.save_profile(profile)?;
        }
        Ok(())
    }

    fn update_micro_adaptive_tuning(
        &self,
        profile: &mut PlayerProfile,
    ) -> Result<(), ProgressionError> {
        let mut stmt = self.conn.prepare(
            "SELECT accuracy_pct, mean_ttk_ms FROM runs
             WHERE profile_id = ?1 ORDER BY id DESC LIMIT 3",
        )?;
        let rows: Vec<(f32, f32)> = stmt
            .query_map(params![profile.id], |r| {
                Ok((r.get::<_, f64>(0)? as f32, r.get::<_, f64>(1)? as f32))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        if rows.len() == 3 {
            let avg_acc = rows.iter().map(|r| r.0).sum::<f32>() / 3.0;
            let avg_ttk = rows.iter().map(|r| r.1).sum::<f32>() / 3.0;
            let tier_ttk_target = match profile.tier_band() {
                RankTierBand::IronBronze => 720.0,
                RankTierBand::SilverGold => 560.0,
                RankTierBand::PlatDiamond => 430.0,
                RankTierBand::AscendantImmortal => 340.0,
                RankTierBand::Radiant => 280.0,
            };
            if avg_acc > 65.0 && avg_ttk > 1.0 && avg_ttk <= tier_ttk_target * 0.85 {
                profile.jiggle_scale = (profile.jiggle_scale * 0.92).max(0.76);
                profile.counter_boost = (profile.counter_boost + 0.06).min(0.25);
            }
        }
        Ok(())
    }

    fn add_weapon_xp(
        &self,
        profile_id: i64,
        weapon: WeaponId,
        xp_gained: u32,
    ) -> Result<(), ProgressionError> {
        let existing: Option<(u32, u32)> = self
            .conn
            .query_row(
                "SELECT xp, level FROM mastery WHERE profile_id = ?1 AND weapon = ?2",
                params![profile_id, weapon.name()],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, i64>(1)? as u32)),
            )
            .optional()?;
        let (mut xp, mut lvl) = existing.unwrap_or((0, 1));
        xp = xp.saturating_add(xp_gained);
        while lvl < 100 && xp >= PlayerProfile::xp_for_next_level(lvl) {
            xp -= PlayerProfile::xp_for_next_level(lvl);
            lvl += 1;
        }
        self.conn.execute(
            "INSERT INTO mastery (profile_id, weapon, xp, level)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(profile_id, weapon) DO UPDATE SET xp = excluded.xp, level = excluded.level",
            params![profile_id, weapon.name(), i64::from(xp), i64::from(lvl)],
        )?;
        Ok(())
    }

    fn save_profile(&self, profile: &PlayerProfile) -> Result<(), ProgressionError> {
        self.conn.execute(
            "UPDATE profiles
             SET calibrated = ?1, rank_index = ?2, rr = ?3, level = ?4, total_xp = ?5,
                 jiggle_scale = ?6, counter_boost = ?7, pending_trial_target_rank = ?8
             WHERE id = ?9",
            params![
                i64::from(profile.calibrated),
                i64::from(profile.rank_index),
                i64::from(profile.rr),
                i64::from(profile.level),
                i64::from(profile.total_xp),
                f64::from(profile.jiggle_scale),
                f64::from(profile.counter_boost),
                profile.pending_trial_target_rank.map(i64::from),
                profile.id,
            ],
        )?;
        Ok(())
    }

    pub fn recent_runs(
        &self,
        profile_id: i64,
        limit: usize,
    ) -> Result<Vec<RunHistoryEntry>, ProgressionError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, drill_kind, goal_key, bot_mode, weapon, score, accuracy_pct, hs_pct, kps, deadzone_pct, rr_delta
             FROM runs WHERE profile_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![profile_id, limit as i64], |r| {
                let raw_weapon: String = r.get(4)?;
                let weapon = WeaponId::from_db_str(&raw_weapon)
                    .map_or(raw_weapon, |w| w.name().to_owned());
                Ok(RunHistoryEntry {
                    id: r.get(0)?,
                    drill_kind: r.get(1)?,
                    goal_key: r.get(2)?,
                    bot_mode: r.get(3)?,
                    weapon,
                    score: r.get::<_, i64>(5)? as i32,
                    accuracy_pct: r.get::<_, f64>(6)? as f32,
                    hs_pct: r.get::<_, f64>(7)? as f32,
                    kps: r.get::<_, f64>(8)? as f32,
                    deadzone_pct: r.get::<_, f64>(9)? as f32,
                    rr_delta: r.get::<_, i64>(10)? as i32,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn weapon_masteries(
        &self,
        profile_id: i64,
    ) -> Result<Vec<WeaponMasteryInfo>, ProgressionError> {
        let mut stmt = self.conn.prepare(
            "SELECT weapon, level, xp FROM mastery WHERE profile_id = ?1 ORDER BY weapon ASC",
        )?;
        let rows = stmt
            .query_map(params![profile_id], |r| {
                let raw_weapon: String = r.get(0)?;
                let weapon = WeaponId::from_db_str(&raw_weapon)
                    .map_or(raw_weapon, |w| w.name().to_owned());
                Ok(WeaponMasteryInfo {
                    weapon,
                    level: r.get::<_, i64>(1)? as u32,
                    xp: r.get::<_, i64>(2)? as u32,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::{ShotDiagnosticRecord, build_post_run_report};
    use crate::sim::scenarios::{AngleHoldPreset, DrillMetrics};

    #[test]
    fn sqlite_round_trip_promotion_trial_and_adaptive_tuning_work() {
        let db = ProgressionDb::open_in_memory().expect("in-memory sqlite");
        let mut profile = db.load_or_create_default_profile().expect("profile");

        // Calibrate into Gold 3 (rank_index = 11)
        db.apply_calibration_result(&mut profile, 72.0)
            .expect("calibrate");
        assert!(profile.calibrated);
        profile.rank_index = 11; // Gold 3
        profile.rr = 90;

        let metrics = DrillMetrics {
            elapsed_sec: 30.0,
            duration_sec: 30.0,
            shots_fired: 20,
            shots_hit: 18,
            headshots: 14,
            first_bullet_shots: 18,
            first_bullet_hits: 14,
            deadzone_shots: 20,
            moving_shots: 0,
            kills: 15,
            score: 2100,
            strafe_reversals: 15,
            deadzone_penalties: 0,
            sum_ttk_ms: 4200.0,
            ttk_samples: 15,
            ..Default::default()
        };
        let shots = vec![ShotDiagnosticRecord {
            tick: 120,
            time_sec: 1.0,
            hit: true,
            headshot: true,
            kill: true,
            in_deadzone: true,
            player_speed_ratio: 0.0,
            is_first_bullet: true,
            movement_error_deg: 0.0,
            firing_error_deg: 0.0,
            flick_yaw_err_deg: 0.1,
            flick_pitch_err_deg: 0.05,
            path_efficiency_pct: Some(92.0),
            overflick_pct: Some(8.0),
            click_timing_ms: Some(40.0),
            ttk_ms: Some(260.0),
            silhouette_uv: Some([0.0, 0.9]),
        }];

        let mut report = build_post_run_report(&metrics, &shots, 0, 0, 0);
        // 3 crisp runs trigger Promotion Trial at Gold 3 -> Platinum 1 and micro-adaptive tightening
        for _ in 0..3 {
            db.record_run(
                &mut profile,
                DrillKind::AngleHold(AngleHoldPreset::MidAngle18m),
                WeaponId::Rifle,
                &mut report,
            )
            .expect("record run");
        }
        assert_eq!(profile.pending_trial_target_rank, Some(12));
        assert!(profile.jiggle_scale < 1.0);

        // Failing gate test
        let fail_gate = PromotionTrialGate::for_target_rank(12);
        assert!(!fail_gate.evaluate(30.0, 15.0, 520.0));
        // Passing gate evaluation promotes Gold 3 -> Platinum 1
        let promoted = db
            .evaluate_promotion_trial(&mut profile, &report)
            .expect("trial eval");
        assert!(promoted);
        assert_eq!(profile.rank_index, 12);
        assert_eq!(profile.rank_name(), "Platinum 1");

        let history = db.recent_runs(profile.id, 5).expect("runs");
        assert_eq!(history.len(), 3);
        let masteries = db.weapon_masteries(profile.id).expect("mastery");
        assert_eq!(masteries.len(), 1);
    }

    #[test]
    fn scored_run_tracks_rr_pillars_and_career_pb_by_goal_and_bot_mode() {
        let db = ProgressionDb::open_in_memory().expect("in-memory sqlite");
        let mut profile = db.load_or_create_default_profile().expect("profile");
        let start_rr = profile.rr;

        let metrics = DrillMetrics {
            elapsed_sec: 32.0,
            shots_fired: 55,
            shots_hit: 50,
            headshots: 42,
            first_bullet_shots: 50,
            first_bullet_hits: 42,
            deadzone_shots: 54,
            moving_shots: 1,
            kills: 50,
            score: 74_200,
            sum_ttk_ms: 14_000.0,
            ttk_samples: 50,
            ..Default::default()
        };
        let shots = vec![ShotDiagnosticRecord {
            tick: 128,
            time_sec: 1.0,
            hit: true,
            headshot: true,
            kill: true,
            in_deadzone: true,
            player_speed_ratio: 0.0,
            is_first_bullet: true,
            movement_error_deg: 0.0,
            firing_error_deg: 0.0,
            flick_yaw_err_deg: 0.2,
            flick_pitch_err_deg: 0.1,
            path_efficiency_pct: Some(90.0),
            overflick_pct: Some(10.0),
            click_timing_ms: Some(45.0),
            ttk_ms: Some(280.0),
            silhouette_uv: Some([0.0, 0.91]),
        }];

        let mut report = build_post_run_report(&metrics, &shots, 0, 0, 0);
        db.record_scored_run(
            &mut profile,
            RunRecordSpec {
                drill: DrillKind::DeadzoneStrafe,
                goal: DrillGoal::BotQuota(50),
                bot_mode: BotMovementMode::Strafe,
                weapon: WeaponId::Rifle,
            },
            &mut report,
        )
        .expect("record scored run");

        assert!(report.ranked_run);
        assert_eq!(report.rr_before, start_rr);
        assert!((-15..=30).contains(&report.rr_delta));
        assert!(report.rr_delta > 0);
        assert!(report.xp_gained > 0);

        let pb_strafe = db
            .personal_best_for_mode(
                profile.id,
                DrillKind::DeadzoneStrafe,
                DrillGoal::BotQuota(50),
                BotMovementMode::Strafe,
            )
            .expect("pb query")
            .expect("strafe pb present");
        assert_eq!(pb_strafe.best_score, 74_200);

        let pb_static = db
            .personal_best_for_mode(
                profile.id,
                DrillKind::DeadzoneStrafe,
                DrillGoal::BotQuota(50),
                BotMovementMode::Static,
            )
            .expect("static pb query");
        assert!(pb_static.is_none());

        let career = db.career_overview(profile.id).expect("career overview");
        assert_eq!(career.personal_bests.len(), 1);
        assert_eq!(career.recent_runs.len(), 1);
        assert!(career.pillar_averages.iter().any(|&v| v > 0.0));
    }

    #[test]
    fn legacy_sqlite_weapon_strings_migrate_cleanly_to_rifle_and_awp() {
        let db = ProgressionDb::open_in_memory().expect("in-memory sqlite");
        let profile = db.load_or_create_default_profile().expect("profile");

        for legacy_w in ["Vandal", "Phantom", "Sheriff", "Operator"] {
            db.conn
                .execute(
                    "INSERT INTO runs (profile_id, drill_kind, goal_key, bot_mode, weapon, tier, score, accuracy_pct,
                                       first_bullet_hs_pct, hs_pct, kps, mean_ttk_ms, deadzone_pct,
                                       path_efficiency_pct, rr_delta, xp_gained)
                     VALUES (?1, 'micro_adjust', 'timed_60', 'Static', ?2, 'Gold 2', 12000, 75.0, 60.0, 65.0, 1.5, 310.0, 96.0, 88.0, 12, 180)",
                    params![profile.id, legacy_w],
                )
                .expect("insert legacy run");
            db.conn
                .execute(
                    "INSERT INTO mastery (profile_id, weapon, xp, level) VALUES (?1, ?2, 120, 2)",
                    params![profile.id, legacy_w],
                )
                .expect("insert legacy mastery");
        }

        // Re-running init_schema migrates colliding legacy weapons into canonical Rifle + AWP
        db.init_schema().expect("migrate legacy db safely");

        let runs = db.recent_runs(profile.id, 10).expect("runs load");
        assert_eq!(runs.len(), 4);
        assert!(runs.iter().any(|r| r.weapon == "AWP"));
        assert_eq!(runs.iter().filter(|r| r.weapon == "Rifle").count(), 3);
        assert!(runs
            .iter()
            .all(|r| r.weapon == "Rifle" || r.weapon == "AWP"));

        let masteries = db.weapon_masteries(profile.id).expect("mastery load");
        assert_eq!(masteries.len(), 2);
        assert!(masteries.iter().any(|m| m.weapon == "Rifle" && m.level >= 2));
        assert!(masteries.iter().any(|m| m.weapon == "AWP" && m.level >= 2));
    }
}
