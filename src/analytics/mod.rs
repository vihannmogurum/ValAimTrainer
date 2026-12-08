use glam::Vec3;

use crate::sim::bot_ai::{BotRenderSnapshot, MAX_BOTS};
use crate::sim::hitbox::{AgentHitboxSpec, intersect_ray_sphere};
use crate::sim::scenarios::{DrillMetrics, DrillSession, TickCombatEvent};
use crate::sim::tick::TICK_DT_F32;

/// Compact 16-byte bot snapshot inside a recorded 128-tick replay frame.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ReplayBotState {
    pub pos: [f32; 3],
    pub yaw_crouch_flags: u32,
}

impl ReplayBotState {
    #[must_use]
    pub fn pack(snap: &BotRenderSnapshot) -> Self {
        let yaw_q = (((snap.yaw_rad.rem_euclid(std::f32::consts::TAU)) / std::f32::consts::TAU)
            * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as u32;
        let crouch_q = (snap.crouch_t.clamp(0.0, 1.0) * 255.0).round() as u32;
        let alive_bit = u32::from(snap.alive) << 24;
        let exposed_bit = u32::from(snap.exposed) << 25;
        let stride_q = (((snap.stride_phase.rem_euclid(std::f32::consts::TAU))
            / std::f32::consts::TAU)
            * 31.0)
            .round()
            .clamp(0.0, 31.0) as u32;
        let striding_bit = u32::from(snap.stride_amp > 0.12) << 31;
        Self {
            pos: [snap.pos.x, snap.pos.y, snap.pos.z],
            yaw_crouch_flags: yaw_q
                | (crouch_q << 16)
                | alive_bit
                | exposed_bit
                | (stride_q << 26)
                | striding_bit,
        }
    }

    #[must_use]
    pub fn unpack(&self) -> BotRenderSnapshot {
        let yaw_q = (self.yaw_crouch_flags & 0xFFFF) as f32;
        let crouch_q = ((self.yaw_crouch_flags >> 16) & 0xFF) as f32;
        let alive = (self.yaw_crouch_flags & (1 << 24)) != 0;
        let exposed = (self.yaw_crouch_flags & (1 << 25)) != 0;
        let stride_q = ((self.yaw_crouch_flags >> 26) & 0x1F) as f32;
        let is_striding = (self.yaw_crouch_flags & (1 << 31)) != 0;
        let pos = Vec3::new(self.pos[0], self.pos[1], self.pos[2]);
        BotRenderSnapshot {
            pos,
            prev_pos: pos,
            yaw_rad: (yaw_q / 65535.0) * std::f32::consts::TAU,
            crouch_t: crouch_q / 255.0,
            stride_phase: (stride_q / 31.0) * std::f32::consts::TAU,
            stride_amp: if is_striding { 1.0 } else { 0.0 },
            alive,
            exposed,
        }
    }
}

/// Compact 164-byte replay frame recorded at 128 Hz (`< 1.3 MB` per 60-second run).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ReplayTickFrame {
    pub player_eye: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub vel: [f32; 3],
    pub shot_flags: u32,
    pub bots: [ReplayBotState; MAX_BOTS],
}

/// Per-shot Aimlabs-grade diagnostic telemetry record.
#[derive(Debug, Clone, Copy)]
pub struct ShotDiagnosticRecord {
    pub tick: u64,
    pub time_sec: f32,
    pub hit: bool,
    pub headshot: bool,
    pub kill: bool,
    pub in_deadzone: bool,
    pub player_speed_ratio: f32,
    pub is_first_bullet: bool,
    pub movement_error_deg: f32,
    pub firing_error_deg: f32,
    pub flick_yaw_err_deg: f32,
    pub flick_pitch_err_deg: f32,
    pub path_efficiency_pct: Option<f32>,
    pub overflick_pct: Option<f32>,
    pub click_timing_ms: Option<f32>,
    pub ttk_ms: Option<f32>,
    pub silhouette_uv: Option<[f32; 2]>,
}

/// Complete post-run diagnostic report computed from a drill session.
#[derive(Debug, Clone)]
pub struct PostRunReport {
    pub score: i32,
    pub duration_sec: f32,
    pub shots_fired: u32,
    pub shots_hit: u32,
    pub kills: u32,
    pub first_bullet_hs_pct: f32,
    pub overall_accuracy_pct: f32,
    pub headshot_pct: f32,
    pub kps: f32,
    pub deadzone_discipline_pct: f32,
    pub moving_shot_pct: f32,
    pub path_efficiency_pct: f32,
    pub mean_overflick_pct: f32,
    pub mean_flick_err_deg: f32,
    pub mean_click_timing_ms: f32,
    pub p50_ttk_ms: f32,
    pub p90_ttk_ms: f32,
    pub median_ttk_ms: f32,
    pub micro_flick_precision_score: f32,
    pub pillar_scores: [f32; 5],
    pub pace_series: Vec<[f64; 2]>,
    pub choke_windows: Vec<[f64; 2]>,
    pub flick_error_series: Vec<(u64, f64, f64)>,
    pub click_timing_series: Vec<(u64, f64, f64)>,
    pub ttk_histogram_bins: Vec<(String, f64)>,
    pub silhouette_impacts: Vec<([f32; 2], bool)>,
    pub ranked_run: bool,
    pub rr_before: u8,
    pub rr_after: u8,
    pub rr_delta: i32,
    pub xp_gained: u32,
    pub pb_delta: i32,
    pub goal_label: String,
    pub bot_mode_label: String,
}

impl PostRunReport {
    #[must_use]
    pub fn speed_precision_bias_label(&self) -> &'static str {
        if self.kps >= 3.2 && self.overall_accuracy_pct < 88.0 {
            "Speed-Biased"
        } else if self.overall_accuracy_pct >= 94.0 && self.kps < 3.0 {
            "Precision-Biased"
        } else {
            "Balanced"
        }
    }
}

/// Zero-allocation runtime recorder collecting 128 Hz replay frames and shot diagnostics.
#[derive(Debug, Clone)]
pub struct RunTelemetryRecorder {
    pub replay_frames: Vec<ReplayTickFrame>,
    pub shots: Vec<ShotDiagnosticRecord>,
    prev_aim_dir: Option<Vec3>,
    segment_start_dir: Option<Vec3>,
    segment_travel_deg: f32,
    head_enter_tick: Option<u64>,
    head_enter_bot: Option<usize>,
    last_shot_tick: u64,
}

impl Default for RunTelemetryRecorder {
    fn default() -> Self {
        Self::new(8192, 512)
    }
}

impl RunTelemetryRecorder {
    #[must_use]
    pub fn new(frame_capacity: usize, shot_capacity: usize) -> Self {
        Self {
            replay_frames: Vec::with_capacity(frame_capacity),
            shots: Vec::with_capacity(shot_capacity),
            prev_aim_dir: None,
            segment_start_dir: None,
            segment_travel_deg: 0.0,
            head_enter_tick: None,
            head_enter_bot: None,
            last_shot_tick: 0,
        }
    }

    pub fn clear(&mut self) {
        self.replay_frames.clear();
        self.shots.clear();
        self.prev_aim_dir = None;
        self.segment_start_dir = None;
        self.segment_travel_deg = 0.0;
        self.head_enter_tick = None;
        self.head_enter_bot = None;
        self.last_shot_tick = 0;
    }

    /// Approximate heap memory used by the recorded replay frame buffer in bytes.
    #[must_use]
    pub fn replay_memory_bytes(&self) -> usize {
        self.replay_frames.len() * std::mem::size_of::<ReplayTickFrame>()
    }

    /// Records one 128 Hz tick without allocating when within pre-allocated capacity.
    pub fn record_tick(
        &mut self,
        session: &DrillSession,
        yaw_deg: f64,
        pitch_deg: f64,
        aim_dir: Vec3,
        event: &TickCombatEvent,
    ) {
        if let Some(prev) = self.prev_aim_dir {
            let step_deg = prev.dot(aim_dir).clamp(-1.0, 1.0).acos().to_degrees();
            self.segment_travel_deg += step_deg;
        } else {
            self.segment_start_dir = Some(aim_dir);
        }
        self.prev_aim_dir = Some(aim_dir);

        let eye_pos = session.player.pos + Vec3::new(0.0, session.player.eye_height_m, 0.0);

        // Track click timing (when aim ray enters/exits closest alive bot head sphere)
        let entered_bot = find_aim_on_head_bot(session, eye_pos, aim_dir, &session.hitbox);
        match (entered_bot, self.head_enter_bot) {
            (Some(b), Some(prev_b)) if b == prev_b => {}
            (Some(b), _) => {
                self.head_enter_bot = Some(b);
                self.head_enter_tick = Some(session.tick_index);
            }
            (None, _) => {
                self.head_enter_bot = None;
                self.head_enter_tick = None;
            }
        }

        // Pack compact 128 Hz replay frame
        if self.replay_frames.len() < self.replay_frames.capacity() {
            let mut bots = [ReplayBotState::default(); MAX_BOTS];
            for (i, slot) in bots.iter_mut().enumerate() {
                let snap = session.bot_snapshot(i);
                *slot = ReplayBotState::pack(&snap);
            }
            let mut shot_flags = u32::from(event.shot_fired);
            if event.hit {
                shot_flags |= 1 << 1;
            }
            if event.headshot {
                shot_flags |= 1 << 2;
            }
            if event.kill {
                shot_flags |= 1 << 3;
            }
            self.replay_frames.push(ReplayTickFrame {
                player_eye: [eye_pos.x, eye_pos.y, eye_pos.z],
                yaw_deg: yaw_deg as f32,
                pitch_deg: pitch_deg as f32,
                vel: [
                    session.player.vel.x,
                    session.player.vel.y,
                    session.player.vel.z,
                ],
                shot_flags,
                bots,
            });
        }

        if event.shot_fired && self.shots.len() < self.shots.capacity() {
            let (flick_yaw_err_deg, flick_pitch_err_deg) =
                compute_nearest_head_signed_error(session, eye_pos, yaw_deg, pitch_deg);

            let click_timing_ms = self.head_enter_tick.map(|t| {
                session.tick_index.saturating_sub(t) as f32 * TICK_DT_F32 * 1000.0
            });

            let mut path_eff = None;
            let mut overflick = None;
            if event.kill {
                if let Some(start_dir) = self.segment_start_dir {
                    let optimal_deg = start_dir.dot(aim_dir).clamp(-1.0, 1.0).acos().to_degrees();
                    if optimal_deg > 0.5 && self.segment_travel_deg > 0.5 {
                        let eff = (optimal_deg / self.segment_travel_deg).clamp(0.0, 1.0) * 100.0;
                        let over = ((self.segment_travel_deg - optimal_deg).max(0.0) / optimal_deg)
                            * 100.0;
                        path_eff = Some(eff);
                        overflick = Some(over);
                    }
                }
                self.segment_start_dir = Some(aim_dir);
                self.segment_travel_deg = 0.0;
            }

            let is_first_bullet = session.tick_index.saturating_sub(self.last_shot_tick) > 38
                || session.weapon.burst_count <= 1;
            self.last_shot_tick = session.tick_index;

            self.shots.push(ShotDiagnosticRecord {
                tick: session.tick_index,
                time_sec: session.metrics.elapsed_sec,
                hit: event.hit,
                headshot: event.headshot,
                kill: event.kill,
                in_deadzone: event.in_deadzone,
                player_speed_ratio: event.player_speed_ratio,
                is_first_bullet,
                movement_error_deg: event.movement_error_deg,
                firing_error_deg: event.firing_error_deg,
                flick_yaw_err_deg,
                flick_pitch_err_deg,
                path_efficiency_pct: path_eff,
                overflick_pct: overflick,
                click_timing_ms,
                ttk_ms: event.ttk_ms,
                silhouette_uv: event.hit.then_some(event.hit_uv),
            });
        }
    }

    /// Generates the complete Aimlabs-style post-run diagnostic report from recorded telemetry.
    #[must_use]
    pub fn build_report(&self, metrics: &DrillMetrics, rr_delta: i32, xp_gained: u32, pb_delta: i32) -> PostRunReport {
        build_post_run_report(metrics, &self.shots, rr_delta, xp_gained, pb_delta)
    }
}

/// Pure function computing Aimlabs metrics, percentiles, and synced plot series from shot logs.
#[must_use]
pub fn build_post_run_report(
    metrics: &DrillMetrics,
    shots: &[ShotDiagnosticRecord],
    rr_delta: i32,
    xp_gained: u32,
    pb_delta: i32,
) -> PostRunReport {
    let dur = metrics.elapsed_sec.max(1.0);
    let kps = metrics.kills as f32 / dur;
    let first_bullet_hs_pct = metrics.first_bullet_hs_pct();
    let overall_accuracy_pct = metrics.accuracy_pct();
    let headshot_pct = metrics.headshot_pct();
    let deadzone_discipline_pct = metrics.deadzone_discipline_pct();
    let moving_shot_pct = 100.0 - deadzone_discipline_pct;

    // Path efficiency & overflick
    let mut eff_sum = 0.0_f32;
    let mut eff_n = 0_u32;
    let mut over_sum = 0.0_f32;
    for s in shots {
        if let Some(eff) = s.path_efficiency_pct {
            eff_sum += eff;
            over_sum += s.overflick_pct.unwrap_or(0.0);
            eff_n += 1;
        }
    }
    let path_efficiency_pct = if eff_n > 0 { eff_sum / eff_n as f32 } else { 78.0 };
    let mean_overflick_pct = if eff_n > 0 { over_sum / eff_n as f32 } else { 0.0 };

    // Click timing
    let mut ct_sum = 0.0_f32;
    let mut ct_n = 0_u32;
    let mut click_timing_series = Vec::with_capacity(shots.len());
    let mut flick_error_series = Vec::with_capacity(shots.len());
    let mut ttks = Vec::new();
    let mut silhouette_impacts = Vec::new();
    let mut abs_flick_err_sum = 0.0_f32;

    for s in shots {
        let total_err = s.flick_yaw_err_deg.hypot(s.flick_pitch_err_deg);
        abs_flick_err_sum += total_err;
        flick_error_series.push((s.tick, f64::from(s.time_sec), f64::from(s.flick_yaw_err_deg)));

        if let Some(ct) = s.click_timing_ms {
            ct_sum += ct;
            ct_n += 1;
            click_timing_series.push((s.tick, f64::from(s.time_sec), f64::from(ct)));
        }
        if let Some(ttk) = s.ttk_ms {
            ttks.push(ttk);
        }
        if let Some(uv) = s.silhouette_uv {
            silhouette_impacts.push((uv, s.headshot));
        }
    }

    let mean_click_timing_ms = if ct_n > 0 { ct_sum / ct_n as f32 } else { 0.0 };
    let mean_flick_err_deg = if shots.is_empty() {
        1.5
    } else {
        abs_flick_err_sum / shots.len() as f32
    };
    let micro_flick_precision_score = (100.0 - mean_flick_err_deg * 16.0).clamp(15.0, 100.0);

    // P50 / P90 TTK
    ttks.sort_by(|a, b| a.total_cmp(b));
    let p50_ttk_ms = percentile_sorted(&ttks, 0.50);
    let p90_ttk_ms = percentile_sorted(&ttks, 0.90);
    let median_ttk_ms = if ttks.is_empty() {
        metrics.mean_ttk_ms()
    } else {
        p50_ttk_ms
    };

    // Pace & Choke Detector (2.0-second rolling windows across run)
    let bucket_count = ((dur / 2.0).ceil() as usize).clamp(1, 120);
    let mut bucket_kills = vec![0_u32; bucket_count];
    for s in shots {
        if s.kill {
            let b = ((s.time_sec / 2.0).floor() as usize).min(bucket_count - 1);
            bucket_kills[b] += 1;
        }
    }
    let mut pace_series = Vec::with_capacity(bucket_count);
    let mut peak_kps = 0.0_f64;
    for (idx, &k) in bucket_kills.iter().enumerate() {
        let local_kps = f64::from(k) / 2.0;
        if local_kps > peak_kps {
            peak_kps = local_kps;
        }
        pace_series.push([(idx as f64 + 0.5) * 2.0, local_kps]);
    }
    let choke_windows: Vec<[f64; 2]> = pace_series
        .iter()
        .copied()
        .filter(|p| peak_kps > 0.25 && p[1] < peak_kps * 0.55)
        .collect();

    // TTK Histogram bins (<200, 200-350, 350-500, 500-750, 750+)
    let mut bins = [0_u32; 5];
    for &t in &ttks {
        let idx = if t < 200.0 {
            0
        } else if t < 350.0 {
            1
        } else if t < 500.0 {
            2
        } else if t < 750.0 {
            3
        } else {
            4
        };
        bins[idx] += 1;
    }
    let ttk_histogram_bins = vec![
        ("<200ms".to_owned(), f64::from(bins[0])),
        ("200-350".to_owned(), f64::from(bins[1])),
        ("350-500".to_owned(), f64::from(bins[2])),
        ("500-750".to_owned(), f64::from(bins[3])),
        ("750+ms".to_owned(), f64::from(bins[4])),
    ];

    // 5 Mechanical Pillars (0..100 each)
    let ttk_ref = if median_ttk_ms <= 1.0 { 520.0 } else { median_ttk_ms };
    let peek_reaction_score = ((820.0 - ttk_ref) / 5.7).clamp(15.0, 100.0);
    let pillar_scores = [
        first_bullet_hs_pct.clamp(0.0, 100.0),
        micro_flick_precision_score,
        deadzone_discipline_pct.clamp(0.0, 100.0),
        peek_reaction_score,
        path_efficiency_pct.clamp(0.0, 100.0),
    ];

    PostRunReport {
        score: metrics.score,
        duration_sec: dur,
        shots_fired: metrics.shots_fired,
        shots_hit: metrics.shots_hit,
        kills: metrics.kills,
        first_bullet_hs_pct,
        overall_accuracy_pct,
        headshot_pct,
        kps,
        deadzone_discipline_pct,
        moving_shot_pct,
        path_efficiency_pct,
        mean_overflick_pct,
        mean_flick_err_deg,
        mean_click_timing_ms,
        p50_ttk_ms,
        p90_ttk_ms,
        median_ttk_ms,
        micro_flick_precision_score,
        pillar_scores,
        pace_series,
        choke_windows,
        flick_error_series,
        click_timing_series,
        ttk_histogram_bins,
        silhouette_impacts,
        ranked_run: false,
        rr_before: 0,
        rr_after: 0,
        rr_delta,
        xp_gained,
        pb_delta,
        goal_label: "Drill".to_owned(),
        bot_mode_label: "Peeks".to_owned(),
    }
}

fn percentile_sorted(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let pos = (sorted.len() - 1) as f32 * p.clamp(0.0, 1.0);
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f32;
    sorted[lo] + (sorted[hi] - sorted[lo]) * frac
}

fn find_aim_on_head_bot(
    session: &DrillSession,
    eye_pos: Vec3,
    aim_dir: Vec3,
    hitbox: &AgentHitboxSpec,
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for idx in 0..MAX_BOTS {
        let snap = session.bot_snapshot(idx);
        if !snap.alive {
            continue;
        }
        let hc = hitbox.head_world_center(snap.pos, snap.crouch_t);
        if let Some(d) = intersect_ray_sphere(eye_pos, aim_dir, hc, hitbox.head_radius * 1.15, 80.0)
            && best.is_none_or(|(_, bd)| d < bd)
        {
            best = Some((idx, d));
        }
    }
    best.map(|(i, _)| i)
}

fn compute_nearest_head_signed_error(
    session: &DrillSession,
    eye_pos: Vec3,
    yaw_deg: f64,
    pitch_deg: f64,
) -> (f32, f32) {
    let mut best_err = (0.0_f32, 0.0_f32);
    let mut best_mag = f32::INFINITY;
    for idx in 0..MAX_BOTS {
        let snap = session.bot_snapshot(idx);
        if !snap.alive {
            continue;
        }
        let hc = session.hitbox.head_world_center(snap.pos, snap.crouch_t);
        let d = hc - eye_pos;
        let horiz = (d.x * d.x + d.z * d.z).sqrt().max(1e-4);
        let target_yaw = d.x.atan2(-d.z).to_degrees();
        let target_pitch = (d.y / horiz).atan().to_degrees();

        let mut dyaw = (yaw_deg as f32 - target_yaw).rem_euclid(360.0);
        if dyaw > 180.0 {
            dyaw -= 360.0;
        }
        let dpitch = pitch_deg as f32 - target_pitch;
        let mag = dyaw.hypot(dpitch);
        if mag < best_mag {
            best_mag = mag;
            best_err = (dyaw, dpitch);
        }
    }
    best_err
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameConfig;
    use crate::input::ActionInputState;
    use crate::sim::bot_ai::RankTierBand;
    use crate::sim::scenarios::{AngleHoldPreset, DrillKind};
    use crate::sim::weapons::{ArmorRule, WeaponId};

    #[test]
    fn path_efficiency_click_timing_and_replay_footprint_meet_budget() {
        let cfg = GameConfig::load_from_file("config/game_config.json").expect("config");
        let mut session = DrillSession::new(
            DrillKind::AngleHold(AngleHoldPreset::MidAngle18m),
            RankTierBand::PlatDiamond,
            WeaponId::Vandal,
            ArmorRule::Standard150,
            60,
            60.0,
            &cfg,
        );
        let mut rec = RunTelemetryRecorder::new(8192, 512);

        // Simulate a 60-second run (7,680 ticks at 128 Hz)
        let dir = Vec3::NEG_Z;
        for _ in 0..7680 {
            let ev = session.step_tick(ActionInputState::default(), 0.0, (dir, Vec3::X, Vec3::Y), &cfg);
            rec.record_tick(&session, 0.0, 0.0, dir, &ev);
        }

        let bytes = rec.replay_memory_bytes();
        assert!(
            bytes < 2 * 1024 * 1024,
            "60s replay must be < 2 MB, got {bytes} bytes"
        );

        let synthetic_shots = vec![
            ShotDiagnosticRecord {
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
                flick_yaw_err_deg: 0.12,
                flick_pitch_err_deg: -0.05,
                path_efficiency_pct: Some(92.0),
                overflick_pct: Some(8.7),
                click_timing_ms: Some(46.875),
                ttk_ms: Some(240.0),
                silhouette_uv: Some([0.05, 0.91]),
            },
            ShotDiagnosticRecord {
                tick: 384,
                time_sec: 3.0,
                hit: true,
                headshot: true,
                kill: true,
                in_deadzone: true,
                player_speed_ratio: 0.0,
                is_first_bullet: true,
                movement_error_deg: 0.0,
                firing_error_deg: 0.0,
                flick_yaw_err_deg: -0.25,
                flick_pitch_err_deg: 0.10,
                path_efficiency_pct: Some(88.0),
                overflick_pct: Some(13.6),
                click_timing_ms: Some(62.5),
                ttk_ms: Some(320.0),
                silhouette_uv: Some([-0.08, 0.89]),
            },
        ];
        let metrics = DrillMetrics {
            elapsed_sec: 4.0,
            duration_sec: 60.0,
            shots_fired: 2,
            shots_hit: 2,
            headshots: 2,
            first_bullet_shots: 2,
            first_bullet_hits: 2,
            deadzone_shots: 2,
            moving_shots: 0,
            kills: 2,
            score: 300,
            strafe_reversals: 2,
            deadzone_penalties: 0,
            sum_ttk_ms: 560.0,
            ttk_samples: 2,
            ..Default::default()
        };
        let report = build_post_run_report(&metrics, &synthetic_shots, 18, 90, 300);
        assert!((report.path_efficiency_pct - 90.0).abs() < 1e-4);
        assert!((report.mean_click_timing_ms - 54.6875).abs() < 1e-4);
        assert!((report.p50_ttk_ms - 280.0).abs() < 1e-4);
        assert!((report.p90_ttk_ms - 312.0).abs() < 1e-4);
    }
}
