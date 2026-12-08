use std::sync::Arc;
use std::time::Instant;

use glam::Vec3;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use val_aim_trainer::analytics::{PostRunReport, RunTelemetryRecorder};
use val_aim_trainer::audio::{AudioEngine, SoundClipId};
use val_aim_trainer::config::GameConfig;
use val_aim_trainer::crosshair::{self, CrosshairErrorState, ValorantCrosshair};
use val_aim_trainer::input::{
    CameraController, CrossDeviceDpiConfig, RawInputReader, SensitivityMapper, SensitivitySettings,
};
use val_aim_trainer::progression::{
    CareerOverview, ModePersonalBest, PlayerProfile, ProgressionDb, RunHistoryEntry, RunRecordSpec,
    WeaponMasteryInfo,
};
use val_aim_trainer::render::{
    GraphicsSettings, RenderContext, RenderFrameParams, SceneBatch, TracerVisual,
    viewmodel_projection_matrix,
};
use val_aim_trainer::sim::bot_ai::{
    BotMovementMode, BotRenderSnapshot, MAX_BOTS, RankTierBand,
};
use val_aim_trainer::sim::movement::MovementPolicy;
use val_aim_trainer::sim::scenarios::{
    AngleHoldPreset, DrillGoal, DrillKind, DrillSession, GRIDSHOT_FLASH_CAP, WarmupPlaylistPreset,
};
use val_aim_trainer::sim::tick::{FixedTickClock, FpsCap, HybridFramePacer, TICK_DT_F32};
use val_aim_trainer::sim::weapons::{ArmorRule, CameraShake, ViewmodelAnimState, WeaponId};
use val_aim_trainer::ui::analytics_ui::{
    ReplayPlaybackState, ReportTab, ReportViewParams, draw_career_screen,
    draw_post_run_report_window, draw_replay_crosshair_trail, draw_replay_scrubber,
};
use val_aim_trainer::ui::{
    self, AppScreen, CombatHudSnapshot, GameplayPreferences, HudFeedbackState, MainMenuMut,
    MenuFlowActions, SettingsMenuMut, SettingsTab, draw_playlists_screen,
};

const DEFAULT_CROSSHAIR_CODE: &str =
    "0;P;c;3;h;0;f;0;0t;1;0l;4;0o;1;0a;1;0f;0;1t;1;1o;0;1a;0.567";
const MAX_TRACERS: usize = 32;

struct PlaylistState {
    preset: WarmupPlaylistPreset,
    stage_idx: usize,
    total_kills: u32,
    total_headshots: u32,
    total_shots: u32,
    total_hits: u32,
    completed: bool,
}

#[derive(Debug, Clone)]
struct CalibrationState {
    stage_idx: usize,
    pillar_accum: f32,
}

enum RunFinishKind {
    StandardDrill,
    CalibrationStage,
    PromotionTrial,
}

struct App {
    screen: AppScreen,
    settings_return_screen: AppScreen,
    settings_tab: SettingsTab,
    report_tab: ReportTab,
    prefs: GameplayPreferences,
    allow_free_move_hold: bool,
    advanced_options_open: bool,
    screen_enter_sec: f32,
    rr_anim_sec: f32,

    game_config: GameConfig,
    config_toast: Option<String>,
    window: Option<Arc<Window>>,
    render_ctx: Option<RenderContext>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,

    raw_input: RawInputReader,
    dpi_converter: CrossDeviceDpiConfig,
    sens_mapper: SensitivityMapper,
    camera: CameraController,
    camera_shake: CameraShake,
    last_reload_audio_t: Option<f32>,
    crosshair: ValorantCrosshair,
    crosshair_code_input: String,
    crosshair_toast: Option<(String, bool)>,

    clock: FixedTickClock,
    frame_pacer: HybridFramePacer,
    fps_cap: FpsCap,
    graphics: GraphicsSettings,

    drill_kind: DrillKind,
    drill_goal: DrillGoal,
    bot_mode: BotMovementMode,
    rank_tier: RankTierBand,
    peeker_latency_ms: u32,
    active_playlist: Option<PlaylistState>,
    calibration: Option<CalibrationState>,
    in_promotion_trial: bool,

    session: DrillSession,
    render_bot_snaps: [BotRenderSnapshot; MAX_BOTS],

    db: Option<ProgressionDb>,
    profile: PlayerProfile,
    run_history: Vec<RunHistoryEntry>,
    masteries: Vec<WeaponMasteryInfo>,
    lobby_pb: Option<ModePersonalBest>,
    lobby_drill_pbs: [Option<i32>; 6],
    career_overview: CareerOverview,
    telemetry: RunTelemetryRecorder,
    active_report: Option<PostRunReport>,
    trial_notice: Option<String>,
    replay: ReplayPlaybackState,

    tracers: [TracerVisual; MAX_TRACERS],
    tracer_cursor: usize,
    viewmodel_anim: ViewmodelAnimState,
    scene_batch: SceneBatch,
    hud_feedback: HudFeedbackState,
    audio: AudioEngine,
    audio_volume: f32,
    audio_muted: bool,

    last_frame_time: Instant,
    smoothed_frame_ms: f32,
    rendered_frames: u64,
    smoke_exit_after: Option<u64>,
    smoke_minimize_cycles: u64,
}

impl App {
    fn new(smoke_exit_after: Option<u64>, smoke_minimize_cycles: u64) -> Self {
        let mut config_toast = None;
        let game_config = match GameConfig::load_from_file("config/game_config.json") {
            Ok(cfg) => cfg,
            Err(err) => {
                eprintln!("Config load error: {err}");
                std::process::exit(1);
            }
        };

        let (db, profile, run_history, masteries) = match ProgressionDb::open("data/progression.db")
        {
            Ok(db) => {
                let prof = match db.load_or_create_default_profile() {
                    Ok(p) => p,
                    Err(e) => {
                        config_toast = Some(format!("SQLite profile fallback: {e}"));
                        fallback_profile()
                    }
                };
                let hist = db.recent_runs(prof.id, 10).unwrap_or_default();
                let mast = db.weapon_masteries(prof.id).unwrap_or_default();
                (Some(db), prof, hist, mast)
            }
            Err(err) => {
                config_toast = Some(format!("SQLite unavailable: {err}"));
                (None, fallback_profile(), Vec::new(), Vec::new())
            }
        };

        let dpi_converter = CrossDeviceDpiConfig::default();
        let mut sens_settings = SensitivitySettings::default();
        dpi_converter.sync_to_settings(&mut sens_settings);
        let sens_mapper = SensitivityMapper::from_config(&game_config.camera, sens_settings);
        let camera = CameraController::new(game_config.camera.pitch_clamp_deg.value);
        let (crosshair, crosshair_toast) = match ValorantCrosshair::from_code(DEFAULT_CROSSHAIR_CODE)
        {
            Ok(ch) => (ch, None),
            Err(err) => (
                ValorantCrosshair::default(),
                Some((format!("Default crosshair fallback: {err}"), true)),
            ),
        };

        let drill_kind = DrillKind::AngleHold(AngleHoldPreset::MidAngle18m);
        let drill_goal = DrillGoal::BotQuota(50);
        let bot_mode = drill_kind.default_bot_movement_mode();
        let rank_tier = profile.tier_band();
        let peeker_latency_ms = 60;
        let prefs = GameplayPreferences::default();

        let (lobby_pb, lobby_drill_pbs, career_overview) = if let Some(database) = db.as_ref() {
            (
                database
                    .personal_best_for_mode(profile.id, drill_kind, drill_goal, bot_mode)
                    .unwrap_or(None),
                database
                    .best_scores_all_drills(profile.id, drill_goal)
                    .unwrap_or([None; 6]),
                database
                    .career_overview(profile.id)
                    .unwrap_or_default(),
            )
        } else {
            (None, [None; 6], CareerOverview::default())
        };

        let mut session = DrillSession::new(
            drill_kind,
            rank_tier,
            WeaponId::Rifle,
            ArmorRule::Standard150,
            peeker_latency_ms,
            0.0,
            &game_config,
        );
        session.jiggle_scale = profile.jiggle_scale;
        session.counter_boost = profile.counter_boost;
        session.reset_drill_configured(drill_kind, drill_goal, bot_mode, 0.0);
        session.weapon.auto_rescope = prefs.operator_auto_rescope;
        session.weapon.hold_to_scope = prefs.operator_hold_to_scope;
        session.weapon.infinite_ammo = prefs.infinite_ammo_drills;

        let audio = AudioEngine::init("assets/overrides/audio");
        let audio_volume = audio.volume();
        let audio_muted = audio.is_muted();
        if config_toast.is_none() {
            config_toast.clone_from(&audio.warning_toast);
        }

        let egui_ctx = egui::Context::default();
        ui::apply_tactical_theme(&egui_ctx);

        Self {
            screen: AppScreen::MainMenu,
            settings_return_screen: AppScreen::MainMenu,
            settings_tab: SettingsTab::ControlsSens,
            report_tab: ReportTab::Charts,
            prefs,
            allow_free_move_hold: false,
            advanced_options_open: false,
            screen_enter_sec: 0.0,
            rr_anim_sec: 0.0,
            clock: FixedTickClock::new(game_config.simulation.tick_rate_hz.value),
            frame_pacer: HybridFramePacer::new(),
            fps_cap: FpsCap::Fps240,
            graphics: GraphicsSettings::default(),
            game_config,
            config_toast,
            window: None,
            render_ctx: None,
            egui_ctx,
            egui_state: None,
            raw_input: RawInputReader::new(),
            dpi_converter,
            sens_mapper,
            camera,
            camera_shake: CameraShake::default(),
            last_reload_audio_t: None,
            crosshair,
            crosshair_code_input: DEFAULT_CROSSHAIR_CODE.to_owned(),
            crosshair_toast,
            drill_kind,
            drill_goal,
            bot_mode,
            rank_tier,
            peeker_latency_ms,
            active_playlist: None,
            calibration: None,
            in_promotion_trial: false,
            session,
            render_bot_snaps: [BotRenderSnapshot::default(); MAX_BOTS],
            db,
            profile,
            run_history,
            masteries,
            lobby_pb,
            lobby_drill_pbs,
            career_overview,
            telemetry: RunTelemetryRecorder::default(),
            active_report: None,
            trial_notice: None,
            replay: ReplayPlaybackState::default(),
            tracers: [TracerVisual {
                start: Vec3::ZERO,
                end: Vec3::ZERO,
                life_sec: 0.0,
                is_headshot: false,
            }; MAX_TRACERS],
            tracer_cursor: 0,
            viewmodel_anim: ViewmodelAnimState::default(),
            scene_batch: SceneBatch::new(),
            hud_feedback: HudFeedbackState::default(),
            audio,
            audio_volume,
            audio_muted,
            last_frame_time: Instant::now(),
            smoothed_frame_ms: 1000.0 / 240.0,
            rendered_frames: 0,
            smoke_exit_after,
            smoke_minimize_cycles,
        }
    }

    fn set_screen(&mut self, next: AppScreen) {
        self.screen = next;
        self.screen_enter_sec = 0.0;
        self.set_cursor_capture(next.should_lock_cursor());
        if next == AppScreen::ActiveDrill {
            let _ = self.clock.advance_frame(); // Flush accumulated wall time on unpause
        }
    }

    fn open_settings_from(&mut self, origin: AppScreen) {
        self.settings_return_screen = origin;
        self.set_screen(AppScreen::Settings);
    }

    fn apply_weapon_prefs(
        weapon: &mut val_aim_trainer::sim::weapons::WeaponController,
        prefs: &GameplayPreferences,
        weapons: &val_aim_trainer::config::WeaponsConfig,
    ) {
        weapon.auto_rescope = prefs.operator_auto_rescope;
        weapon.hold_to_scope = prefs.operator_hold_to_scope;
        weapon.infinite_ammo = prefs.infinite_ammo_drills;
        if prefs.infinite_ammo_drills {
            weapon.instant_refill(weapons);
        }
    }

    fn sync_weapon_prefs(&mut self) {
        Self::apply_weapon_prefs(
            &mut self.session.weapon,
            &self.prefs,
            &self.game_config.weapons,
        );
    }

    fn refresh_progression_cache(&mut self) {
        if let Some(db) = self.db.as_ref() {
            self.run_history = db.recent_runs(self.profile.id, 10).unwrap_or_default();
            self.masteries = db.weapon_masteries(self.profile.id).unwrap_or_default();
            self.lobby_pb = db
                .personal_best_for_mode(
                    self.profile.id,
                    self.drill_kind,
                    self.drill_goal,
                    self.bot_mode,
                )
                .unwrap_or(None);
            self.lobby_drill_pbs = db
                .best_scores_all_drills(self.profile.id, self.drill_goal)
                .unwrap_or([None; 6]);
            self.career_overview = db.career_overview(self.profile.id).unwrap_or_default();
        }
    }

    fn set_cursor_capture(&mut self, capture: bool) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        if capture {
            let locked = window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
            if locked.is_ok() {
                window.set_cursor_visible(false);
                self.raw_input.set_cursor_captured(true);
            }
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
            self.raw_input.set_cursor_captured(false);
        }
    }

    fn push_tracer(&mut self, start: Vec3, end: Vec3, is_headshot: bool) {
        self.tracers[self.tracer_cursor] = TracerVisual {
            start,
            end,
            life_sec: 0.10,
            is_headshot,
        };
        self.tracer_cursor = (self.tracer_cursor + 1) % MAX_TRACERS;
    }

    fn reset_drill_run(&mut self, kind: DrillKind, goal: DrillGoal, bot_mode: BotMovementMode) {
        self.drill_kind = kind;
        self.drill_goal = goal;
        self.bot_mode = bot_mode;
        self.session.tier = self.rank_tier;
        self.session.allow_free_move_hold = self.allow_free_move_hold;
        self.session.jiggle_scale = self.profile.jiggle_scale;
        self.session.counter_boost = self.profile.counter_boost;
        self.session
            .reset_drill_configured(kind, goal, bot_mode, goal.duration_sec());
        self.sync_weapon_prefs();
        self.telemetry.clear();
        self.replay.active = false;
        self.replay.playing = false;
        self.replay.tick_cursor = 0;
        self.hud_feedback = HudFeedbackState::default();
        self.viewmodel_anim.reset();
        self.camera_shake.reset();
        self.last_reload_audio_t = None;
        for tr in &mut self.tracers {
            tr.life_sec = 0.0;
        }
        self.camera.yaw_deg = 0.0;
        self.camera.base_pitch_deg = 0.0;
    }

    fn start_selected_drill(&mut self) {
        self.active_playlist = None;
        self.calibration = None;
        self.in_promotion_trial = false;
        self.reset_drill_run(self.drill_kind, self.drill_goal, self.bot_mode);
        self.set_screen(AppScreen::ActiveDrill);
    }

    fn start_playlist(&mut self, preset: WarmupPlaylistPreset) {
        let stages = preset.stages();
        let (first_drill, first_dur) = stages[0];
        let secs = first_dur.round().max(1.0) as u32;
        self.calibration = None;
        self.in_promotion_trial = false;
        self.reset_drill_run(
            first_drill,
            DrillGoal::Timed(secs),
            first_drill.default_bot_movement_mode(),
        );
        self.active_playlist = Some(PlaylistState {
            preset,
            stage_idx: 0,
            total_kills: 0,
            total_headshots: 0,
            total_shots: 0,
            total_hits: 0,
            completed: false,
        });
        self.set_screen(AppScreen::ActiveDrill);
    }

    fn start_calibration(&mut self) {
        self.active_playlist = None;
        self.in_promotion_trial = false;
        self.trial_notice = Some("Placement Calibration Stage 1/3: Static Micro-Flick (60s)".to_owned());
        self.calibration = Some(CalibrationState {
            stage_idx: 0,
            pillar_accum: 0.0,
        });
        self.reset_drill_run(
            DrillKind::MicroAdjust,
            DrillGoal::Timed(60),
            BotMovementMode::Static,
        );
        self.session.movement_policy = MovementPolicy::Locked { allow_crouch: false };
        self.set_screen(AppScreen::ActiveDrill);
    }

    fn start_promotion_trial(&mut self) {
        self.active_playlist = None;
        self.calibration = None;
        self.in_promotion_trial = true;
        self.trial_notice = Some("Promotion Trial Active (60s): Meet HS%, Deadzone, and TTK gates!".to_owned());
        self.reset_drill_run(
            DrillKind::AngleHold(AngleHoldPreset::MidAngle18m),
            DrillGoal::Timed(60),
            BotMovementMode::HumanizedPeeks,
        );
        self.set_screen(AppScreen::ActiveDrill);
    }

    fn finalize_run(&mut self, finish_kind: RunFinishKind) {
        let mut report = self.telemetry.build_report(&self.session.metrics, 0, 0, 0);

        match finish_kind {
            RunFinishKind::CalibrationStage => {
                let stage_avg = report.pillar_scores.iter().sum::<f32>() / 5.0;
                if let Some(cal) = self.calibration.as_mut() {
                    cal.pillar_accum += stage_avg;
                    if cal.stage_idx < 2 {
                        cal.stage_idx += 1;
                        let (next_kind, mode, title) = if cal.stage_idx == 1 {
                            (
                                DrillKind::DeadzoneStrafe,
                                BotMovementMode::Static,
                                "Calibration Stage 2/3: Deadzone Counter-Strafe (60s)",
                            )
                        } else {
                            (
                                DrillKind::AngleHold(AngleHoldPreset::MidAngle18m),
                                BotMovementMode::HumanizedPeeks,
                                "Calibration Stage 3/3: Peek Defense (60s)",
                            )
                        };
                        self.trial_notice = Some(title.to_owned());
                        self.reset_drill_run(next_kind, DrillGoal::Timed(60), mode);
                        return;
                    }
                    let composite = cal.pillar_accum / 3.0;
                    self.calibration = None;
                    if let Some(db) = self.db.as_ref()
                        && let Err(e) = db.apply_calibration_result(&mut self.profile, composite)
                    {
                        self.config_toast = Some(format!("Calibration save failed: {e}"));
                    }
                    self.rank_tier = self.profile.tier_band();
                    self.trial_notice = Some(format!(
                        "Placement Complete! Placed into {} ({} RR)",
                        self.profile.rank_name(),
                        self.profile.rr
                    ));
                }
            }
            RunFinishKind::PromotionTrial => {
                self.in_promotion_trial = false;
                if let Some(db) = self.db.as_ref() {
                    match db.evaluate_promotion_trial(&mut self.profile, &report) {
                        Ok(true) => {
                            self.rank_tier = self.profile.tier_band();
                            self.trial_notice = Some(format!(
                                "PROMOTION PASSED! Promoted to {} ({} RR)!",
                                self.profile.rank_name(),
                                self.profile.rr
                            ));
                        }
                        Ok(false) => {
                            self.trial_notice = Some(format!(
                                "Promotion Trial Not Passed — RR reset to {} in {}",
                                self.profile.rr,
                                self.profile.rank_name()
                            ));
                        }
                        Err(e) => {
                            self.config_toast = Some(format!("Trial save failed: {e}"));
                        }
                    }
                }
            }
            RunFinishKind::StandardDrill => {
                if let Some(db) = self.db.as_ref() {
                    if let Err(e) = db.record_scored_run(
                        &mut self.profile,
                        RunRecordSpec {
                            drill: self.drill_kind,
                            goal: self.session.goal,
                            bot_mode: self.session.bot_movement_mode,
                            weapon: self.session.weapon.primary_weapon,
                        },
                        &mut report,
                    ) {
                        self.config_toast = Some(format!("SQLite run save failed: {e}"));
                    } else {
                        self.rank_tier = self.profile.tier_band();
                        if self.profile.pending_trial_target_rank.is_some() {
                            self.trial_notice =
                                Some("Promotion Boundary Reached! Launch 60s Promotion Trial!".to_owned());
                        }
                    }
                }
            }
        }

        self.refresh_progression_cache();
        self.report_tab = ReportTab::Charts;
        self.rr_anim_sec = 0.0;
        self.active_report = Some(report);
        self.set_screen(AppScreen::PostRunReport);
    }

    fn step_simulation_tick(&mut self) {
        let tick_input = self.raw_input.consume_tick_input();
        self.session.tier = self.rank_tier;
        self.session.peeker_latency_ms = self.peeker_latency_ms;

        let basis = self.camera.basis_with_recoil(
            self.session.weapon.recoil_yaw_deg,
            self.session.weapon.recoil_pitch_offset(),
        );
        let eye_pos =
            self.session.player.pos + Vec3::new(0.0, self.session.player.eye_height_m, 0.0);

        let prev_weapon = self.session.weapon.active;
        let ev = self
            .session
            .step_tick(tick_input, self.camera.yaw_deg, basis, &self.game_config);
        if self.session.weapon.active != prev_weapon && self.session.weapon.active == WeaponId::Karambit
        {
            self.audio.trigger(SoundClipId::KarambitDraw, 0.78);
        }
        if ev.melee_slash {
            self.audio.trigger(SoundClipId::KarambitSlash, 0.80);
        }
        self.telemetry.record_tick(
            &self.session,
            self.camera.yaw_deg,
            self.camera.base_pitch_deg,
            basis.0,
            &ev,
        );

        if ev.shot_fired {
            self.hud_feedback
                .record_score_event(ev.score_delta, ev.score_event);
            self.hud_feedback.last_total_spread_deg = ev.total_spread_deg;
            self.hud_feedback.last_base_spread_deg = ev.base_spread_deg;
            self.viewmodel_anim.on_shot_fired(ev.weapon);
            let hand_sign = if self.graphics.left_handed_viewmodel {
                -1.0_f32
            } else {
                1.0_f32
            };
            let muzzle_start =
                eye_pos + basis.1 * (0.16 * hand_sign) - basis.2 * 0.14 + basis.0 * 0.42;
            self.push_tracer(muzzle_start, ev.impact_point, ev.headshot);
            let is_gridshot = matches!(self.session.kind, DrillKind::Gridshot(_));
            if is_gridshot {
                if ev.kill {
                    self.hud_feedback.record_hit(true, ev.hit_uv);
                    self.hud_feedback
                        .record_kill(ev.weapon, true, ev.bot_index);
                    let pitch = 1.0 + (self.session.metrics.streak.saturating_sub(1).min(14) as f32) * 0.032;
                    self.audio.trigger_pitched(SoundClipId::GridshotPop, 0.78, pitch);
                } else {
                    self.audio.trigger(SoundClipId::from_weapon(ev.weapon), 0.35);
                }
            } else {
                self.audio.trigger(SoundClipId::from_weapon(ev.weapon), 0.72);
                match ev.weapon {
                    WeaponId::Awp => self.audio.trigger(SoundClipId::AwpBolt, 0.74),
                    WeaponId::Scout => self.audio.trigger(SoundClipId::ScoutBolt, 0.72),
                    _ => {}
                }

                if ev.hit {
                    self.hud_feedback.record_hit(ev.headshot, ev.hit_uv);
                    if ev.headshot {
                        self.audio.trigger(SoundClipId::HeadshotDing, 0.85);
                    } else {
                        self.audio.trigger(SoundClipId::BodyHit, 0.65);
                    }
                }
                if ev.kill {
                    self.hud_feedback
                        .record_kill(ev.weapon, ev.headshot, ev.bot_index);
                    self.audio.trigger(
                        SoundClipId::from_multi_kill(self.hud_feedback.multi_kill_count),
                        0.80,
                    );
                }
            }
        }

        if let Some(pl) = self.active_playlist.as_mut()
            && !pl.completed
            && self.session.is_finished()
        {
            pl.total_kills += self.session.metrics.kills;
            pl.total_headshots += self.session.metrics.headshots;
            pl.total_shots += self.session.metrics.shots_fired;
            pl.total_hits += self.session.metrics.shots_hit;

            let stages = pl.preset.stages();
            if pl.stage_idx + 1 < stages.len() {
                pl.stage_idx += 1;
                let (next_kind, next_dur) = stages[pl.stage_idx];
                self.reset_drill_run(
                    next_kind,
                    DrillGoal::Timed(next_dur.round().max(1.0) as u32),
                    next_kind.default_bot_movement_mode(),
                );
            } else {
                pl.completed = true;
                self.finalize_run(RunFinishKind::StandardDrill);
            }
        } else if self.session.is_finished() {
            let kind = if self.calibration.is_some() {
                RunFinishKind::CalibrationStage
            } else if self.in_promotion_trial {
                RunFinishKind::PromotionTrial
            } else {
                RunFinishKind::StandardDrill
            };
            self.finalize_run(kind);
        }

        for tr in &mut self.tracers {
            if tr.life_sec > 0.0 {
                tr.life_sec = (tr.life_sec - TICK_DT_F32).max(0.0);
            }
        }
        self.hud_feedback.step_timers(TICK_DT_F32);
    }
}

fn fallback_profile() -> PlayerProfile {
    PlayerProfile {
        id: 1,
        name: "Default".to_owned(),
        calibrated: false,
        rank_index: 6,
        rr: 50,
        level: 1,
        total_xp: 0,
        jiggle_scale: 1.0,
        counter_boost: 0.0,
        pending_trial_target_rank: None,
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let attrs = Window::default_attributes()
            .with_title("VAL Aim Trainer — 1:1 Tactical Mechanics")
            .with_inner_size(LogicalSize::new(1280.0, 720.0));

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                eprintln!("Failed to create window: {err}");
                event_loop.exit();
                return;
            }
        };

        let render_ctx = match RenderContext::new(Arc::clone(&window), self.graphics) {
            Ok(ctx) => ctx,
            Err(err) => {
                eprintln!("Failed to initialize wgpu render context: {err}");
                event_loop.exit();
                return;
            }
        };

        let egui_state = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(render_ctx.device.limits().max_texture_dimension_2d as usize),
        );

        self.window = Some(window);
        self.render_ctx = Some(render_ctx);
        self.egui_state = Some(egui_state);
        self.last_frame_time = Instant::now();
        self.frame_pacer.reset();
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if self.screen == AppScreen::ActiveDrill
            && let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
        {
            self.raw_input.push_raw_mouse_motion(dx, dy);
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if !self.screen.should_lock_cursor()
            && let (Some(window), Some(egui_state)) = (self.window.as_ref(), self.egui_state.as_mut())
        {
            let response = egui_state.on_window_event(window, &event);
            if response.consumed {
                return;
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Focused(false) => {
                self.raw_input.clear_held_inputs();
                if self.screen == AppScreen::ActiveDrill {
                    self.set_screen(AppScreen::Paused);
                } else {
                    self.set_cursor_capture(false);
                }
            }
            WindowEvent::Resized(new_size) => {
                if let Some(render_ctx) = self.render_ctx.as_mut() {
                    render_ctx.resize(new_size);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(KeyCode::Escape) = event.physical_key
                    && event.state == ElementState::Pressed
                    && !event.repeat
                {
                    if self.screen == AppScreen::Settings {
                        let back = self.settings_return_screen;
                        self.set_screen(back);
                        return;
                    }
                    let next = self.screen.on_escape();
                    if next != self.screen {
                        if next == AppScreen::PostRunReport {
                            self.replay.active = false;
                            self.replay.playing = false;
                        }
                        self.set_screen(next);
                    }
                    return;
                }
                if self.screen == AppScreen::ActiveDrill && !event.repeat {
                    if let PhysicalKey::Code(KeyCode::F2) = event.physical_key
                        && event.state == ElementState::Pressed
                    {
                        self.start_selected_drill();
                        return;
                    }
                    if let PhysicalKey::Code(KeyCode::F3) = event.physical_key
                        && event.state == ElementState::Pressed
                    {
                        self.bot_mode = self.bot_mode.next();
                        self.session.apply_bot_movement_mode(self.bot_mode);
                        self.refresh_progression_cache();
                        return;
                    }
                }
                if self.screen == AppScreen::ActiveDrill {
                    self.raw_input.handle_key_event(&event);
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if self.screen == AppScreen::ActiveDrill {
                    if !self.raw_input.is_cursor_captured()
                        && button == MouseButton::Left
                        && state == ElementState::Pressed
                    {
                        self.set_cursor_capture(true);
                        return;
                    }
                    self.raw_input.handle_mouse_button(button, state);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(w) = self.window.as_ref() {
                    let s = w.inner_size();
                    if self.smoke_minimize_cycles > 0 && self.rendered_frames > 2 {
                        let cycle_step = (self.rendered_frames - 3) % 6;
                        if cycle_step == 0 {
                            w.set_minimized(true);
                        } else if cycle_step == 3 {
                            w.set_minimized(false);
                            let _ = w.request_inner_size(LogicalSize::new(1120.0, 680.0));
                        } else if cycle_step == 5 {
                            let _ = w.request_inner_size(LogicalSize::new(1280.0, 720.0));
                        }
                    }
                    if w.is_minimized() == Some(true) || s.width == 0 || s.height == 0 {
                        std::thread::sleep(std::time::Duration::from_millis(16));
                        self.last_frame_time = Instant::now();
                        self.rendered_frames = self.rendered_frames.saturating_add(1);
                        if let Some(limit) = self.smoke_exit_after
                            && self.rendered_frames >= limit
                        {
                            event_loop.exit();
                        }
                        return;
                    }
                }
                let now = Instant::now();
                let dt_sec = (now - self.last_frame_time).as_secs_f32().clamp(0.0001, 0.1);
                let dt_ms = dt_sec * 1000.0;
                self.last_frame_time = now;
                self.smoothed_frame_ms = self.smoothed_frame_ms * 0.92 + dt_ms * 0.08;
                let fps = 1000.0 / self.smoothed_frame_ms.max(0.01);
                self.screen_enter_sec = (self.screen_enter_sec + dt_sec.min(0.05)).min(1.0);
                if self.screen == AppScreen::PostRunReport {
                    self.rr_anim_sec = (self.rr_anim_sec + dt_sec.min(0.05)).min(1.0);
                }
                let screen_enter_t = (self.screen_enter_sec / 0.12).clamp(0.0, 1.0);
                let rr_anim_t = (self.rr_anim_sec / 0.45).clamp(0.0, 1.0);

                // 1. State-gated camera, 128 Hz simulation, or 128-tick replay
                let (eye_pos, view, alpha) = if self.screen == AppScreen::Replay
                    && !self.telemetry.replay_frames.is_empty()
                {
                    if self.replay.playing {
                        self.replay.tick_accum += dt_sec * self.replay.speed;
                        while self.replay.tick_accum >= TICK_DT_F32 {
                            self.replay.tick_accum -= TICK_DT_F32;
                            if self.replay.tick_cursor + 1 < self.telemetry.replay_frames.len() {
                                self.replay.tick_cursor += 1;
                            } else {
                                self.replay.playing = false;
                                break;
                            }
                        }
                    }
                    let frame = &self.telemetry.replay_frames
                        [self.replay.tick_cursor.min(self.telemetry.replay_frames.len() - 1)];
                    for (i, slot) in self.render_bot_snaps.iter_mut().enumerate() {
                        *slot = frame.bots[i].unpack();
                    }
                    let _ = self.raw_input.take_raw_mouse_delta();
                    self.camera.yaw_deg = f64::from(frame.yaw_deg);
                    self.camera.base_pitch_deg = f64::from(frame.pitch_deg);
                    let eye = Vec3::from_array(frame.player_eye);
                    let v = self.camera.view_matrix(eye, 0.0, 0.0);
                    (eye, v, 1.0_f32)
                } else if self.screen.should_tick_sim() {
                    let zoom_factor = self.session.weapon.zoom_factor(&self.game_config.weapons);
                    let is_sniper = self.session.weapon.is_sniper_scoped();
                    let (raw_dx, raw_dy) = self.raw_input.take_raw_mouse_delta();
                    self.camera.apply_raw_delta(
                        &self.sens_mapper,
                        raw_dx,
                        raw_dy,
                        zoom_factor,
                        is_sniper,
                    );

                    let (ticks, alpha) = self.clock.advance_frame();
                    for _ in 0..ticks {
                        if !self.screen.should_tick_sim() {
                            break;
                        }
                        self.step_simulation_tick();
                    }
                    for idx in 0..MAX_BOTS {
                        self.render_bot_snaps[idx] = self.session.bot_snapshot(idx);
                    }
                    let reload_prog_live = self.session.weapon.reload_progress(&self.game_config.weapons);
                    if let Some(t) = reload_prog_live {
                        let prev_t = self.last_reload_audio_t.unwrap_or(0.0);
                        if prev_t < 0.16 && t >= 0.16 {
                            self.audio.trigger(SoundClipId::ReloadMagOut, 0.72);
                        }
                        if prev_t < 0.53 && t >= 0.53 {
                            self.audio.trigger(SoundClipId::ReloadMagIn, 0.80);
                        }
                        if prev_t < 0.70 && t >= 0.70 {
                            self.audio.trigger(SoundClipId::ReloadBoltRack, 0.76);
                        }
                        self.last_reload_audio_t = Some(t);
                    } else {
                        self.last_reload_audio_t = None;
                    }
                    let (shake_pitch, shake_roll) = self.camera_shake.step_with_tactical(
                        dt_sec,
                        reload_prog_live,
                        self.session.weapon.bolt_progress(),
                        self.graphics.camera_shake_enabled,
                    );
                    let eye = self.session.player.interpolated_eye_pos(alpha);
                    let v = self.camera.view_matrix_with_shake(
                        eye,
                        self.session.weapon.recoil_yaw_deg,
                        self.session.weapon.recoil_pitch_offset(),
                        shake_pitch,
                        shake_roll,
                    );
                    (eye, v, alpha)
                } else {
                    // Frozen backdrop camera when in MainMenu / Paused / PostRunReport
                    let _ = self.raw_input.take_raw_mouse_delta();
                    for idx in 0..MAX_BOTS {
                        self.render_bot_snaps[idx] = self.session.bot_snapshot(idx);
                    }
                    let eye = self.session.player.interpolated_eye_pos(1.0);
                    let v = self.camera.view_matrix(eye, 0.0, 0.0);
                    (eye, v, 1.0_f32)
                };

                let (Some(window), Some(render_ctx), Some(egui_state)) = (
                    self.window.as_ref(),
                    self.render_ctx.as_mut(),
                    self.egui_state.as_mut(),
                ) else {
                    return;
                };

                let screen_w = render_ctx.config.width.max(1) as f32;
                let screen_h = render_ctx.config.height.max(1) as f32;
                let aspect = screen_w / screen_h;
                let zoom_factor = if self.screen == AppScreen::ActiveDrill {
                    self.session.weapon.zoom_factor(&self.game_config.weapons)
                } else {
                    1.0
                };
                let proj = self
                    .camera
                    .projection_matrix(&self.sens_mapper, aspect, zoom_factor, 0.05, 180.0);
                let view_proj = proj * view;
                let viewmodel_proj = viewmodel_projection_matrix(aspect);

                self.scene_batch.populate_drill_scene(
                    &self.session.arena,
                    &self.render_bot_snaps,
                    &self.session.hitbox,
                    &self.tracers,
                    alpha,
                    self.graphics.shadows,
                );
                if matches!(self.session.kind, DrillKind::Gridshot(_)) {
                    let mut gs_pts = [(Vec3::ZERO, 0.0_f32); 3];
                    let mut gs_len = 0_usize;
                    for t in &self.session.gridshot_targets {
                        if t.active {
                            gs_pts[gs_len] = (t.pos, t.radius);
                            gs_len += 1;
                        }
                    }
                    let mut gs_flashes = [(Vec3::ZERO, 0.0_f32, 0.0_f32); GRIDSHOT_FLASH_CAP];
                    let mut flash_len = 0_usize;
                    for f in &self.session.gridshot_flashes {
                        if f.active {
                            let frac = 1.0 - (f.timer_sec / 0.060).clamp(0.0, 1.0);
                            gs_flashes[flash_len] = (f.pos, f.radius, frac);
                            flash_len += 1;
                        }
                    }
                    self.scene_batch.push_gridshot_targets(
                        &gs_pts[..gs_len],
                        &gs_flashes[..flash_len],
                        self.graphics.enemy_highlight,
                    );
                }
                let movement_locked = matches!(
                    self.session.movement_policy,
                    MovementPolicy::Locked { .. }
                );
                let active_vm_motion = self.screen == AppScreen::ActiveDrill;
                let (_, vm_right, _) = self.camera.basis_with_recoil(0.0, 0.0);
                let strafe_right_spd = if active_vm_motion {
                    self.session.player.vel.dot(vm_right)
                } else {
                    0.0
                };
                let horiz_spd = if active_vm_motion {
                    self.session.player.horizontal_speed()
                } else {
                    0.0
                };
                let reload_progress = self.session.weapon.reload_progress(&self.game_config.weapons);
                let vm_pose = self.viewmodel_anim.step_frame(
                    dt_sec,
                    &self.session.weapon,
                    horiz_spd,
                    strafe_right_spd,
                    movement_locked || !active_vm_motion,
                    if active_vm_motion { reload_progress } else { None },
                );
                let show_vm = self.graphics.show_viewmodel
                    && matches!(
                        self.screen,
                        AppScreen::ActiveDrill
                            | AppScreen::MainMenu
                            | AppScreen::Playlists
                            | AppScreen::Paused
                    );
                self.scene_batch.populate_viewmodel(
                    vm_pose,
                    show_vm,
                    self.graphics.left_handed_viewmodel,
                );
                if show_vm && !vm_pose.hidden {
                    self.viewmodel_anim.consume_flash_frame();
                }

                let raw_input = egui_state.take_egui_input(window);
                let pixels_per_point = egui_winit::pixels_per_point(&self.egui_ctx, window);
                let hfov_deg = self
                    .sens_mapper
                    .effective_hfov_deg(zoom_factor, f64::from(aspect));
                let move_err_deg = self.session.weapon.current_movement_error_deg(
                    &self.session.player,
                    &self.game_config.movement,
                    &self.game_config.weapons,
                );
                let hipfire_mult = self
                    .session
                    .weapon
                    .hipfire_run_speed_multiplier(&self.game_config.weapons);
                let dz_ratio = self
                    .session
                    .weapon
                    .deadzone_ratio(&self.game_config.weapons);
                let max_run = self
                    .session
                    .player
                    .max_run_speed(&self.game_config.movement, hipfire_mult);
                let deadzone_spd = self.session.player.deadzone_speed_for_ratio(
                    &self.game_config.movement,
                    hipfire_mult,
                    dz_ratio,
                );
                let speed_now = self.session.player.horizontal_speed();
                let in_deadzone = self.session.weapon.is_player_in_deadzone(
                    &self.session.player,
                    &self.game_config.movement,
                    &self.game_config.weapons,
                );
                let reload_progress = if self.session.weapon.reload_timer_sec > 0.0 {
                    let dur = self
                        .session
                        .weapon
                        .active
                        .config(&self.game_config.weapons)
                        .reload_time_sec
                        .as_f32()
                        .max(0.1);
                    Some((1.0 - self.session.weapon.reload_timer_sec / dur).clamp(0.0, 1.0))
                } else {
                    None
                };
                let bolt_ready_fraction = self
                    .session
                    .weapon
                    .bolt_ready_fraction(&self.game_config.weapons);
                let supports_2x = render_ctx.supports_msaa_2x;
                let supports_4x = render_ctx.supports_msaa_4x;

                let mut active_w = self.session.weapon.primary_weapon;
                let mut weapon_switched = false;
                let mut graphics_changed = false;
                let mut audio_changed = false;
                let mut test_audio_clip: Option<SoundClipId> = None;
                let mut drill_changed = false;
                let mut lobby_config_changed = false;
                let mut bot_mode_changed_in_pause = false;
                let mut settings_back_requested = false;
                let mut prefs_changed = false;
                let mut menu_actions = MenuFlowActions::default();
                let mut open_last_report = false;
                let mut analytics_action =
                    val_aim_trainer::ui::analytics_ui::AnalyticsUiAction::default();
                let replay_bytes = self.telemetry.replay_memory_bytes();
                let replay_len = self.telemetry.replay_frames.len();
                let has_last_report = self.active_report.is_some();
                let opened_from_pause = self.settings_return_screen == AppScreen::Paused;

                let mut full_output = self.egui_ctx.run_ui(raw_input, |ui| {
                    let screen_rect = ui.ctx().content_rect();

                    match self.screen {
                        AppScreen::ActiveDrill => {
                            let fg_painter = ui.ctx().layer_painter(egui::LayerId::new(
                                egui::Order::Foreground,
                                egui::Id::unique("valorant_crosshair"),
                            ));
                            crosshair::render_crosshair(
                                &fg_painter,
                                screen_rect,
                                pixels_per_point,
                                &self.crosshair,
                                CrosshairErrorState {
                                    movement_error_deg: move_err_deg,
                                    firing_error_deg: self.session.weapon.firing_error_deg,
                                    is_ads: self.session.weapon.is_ads(),
                                    is_sniper_scoped: self.session.weapon.is_sniper_scoped(),
                                    scope_alpha: self.session.weapon.scope_overlay_alpha(),
                                    pixels_per_degree: (screen_w / hfov_deg as f32),
                                },
                            );
                            ui::draw_shooting_error_hud(
                                ui.ctx(),
                                screen_rect,
                                &self.session.weapon.error_ring,
                                self.prefs.hud_scale_mult,
                            );
                            ui::draw_combat_hud(
                                ui.ctx(),
                                screen_rect,
                                &CombatHudSnapshot {
                                    speed_mps: speed_now,
                                    deadzone_mps: deadzone_spd,
                                    max_run_mps: max_run,
                                    in_deadzone,
                                    show_velocity_pill: self.graphics.show_velocity_pill,
                                    hud_scale_mult: self.prefs.hud_scale_mult,
                                    weapon: self.session.weapon.active,
                                    primary_weapon: self.session.weapon.primary_weapon,
                                    ammo: self.session.weapon.ammo,
                                    mag_size: self
                                        .session
                                        .weapon
                                        .active
                                        .config(&self.game_config.weapons)
                                        .magazine_size
                                        .as_f32() as u32,
                                    infinite_ammo: self.session.weapon.infinite_ammo,
                                    reloading: self.session.weapon.reload_timer_sec > 0.0,
                                    reload_progress,
                                    bolt_ready_fraction,
                                    armor_rule: self.session.armor_rule,
                                    goal: self.session.goal,
                                    bot_mode: self.session.bot_movement_mode,
                                    feedback: &self.hud_feedback,
                                    metrics: &self.session.metrics,
                                    fps,
                                },
                            );
                            if self.session.deadzone_warning_timer_sec > 0.0 {
                                let warn_s = ui::compute_hud_scale(
                                    screen_rect.height(),
                                    self.prefs.hud_scale_mult,
                                );
                                let warn_p = ui.ctx().layer_painter(egui::LayerId::new(
                                    egui::Order::Foreground,
                                    egui::Id::unique("dz_warn"),
                                ));
                                warn_p.text(
                                    egui::pos2(
                                        screen_rect.center().x,
                                        screen_rect.bottom() - 68.0 * warn_s,
                                    ),
                                    egui::Align2::CENTER_BOTTOM,
                                    "COUNTER-STRAFE INTO DEADZONE (<27.5% SPEED)",
                                    egui::FontId::proportional(13.5 * warn_s),
                                    egui::Color32::from_rgb(255, 100, 90),
                                );
                            }
                        }
                        AppScreen::MainMenu => {
                            let mut mm = MainMenuMut {
                                profile: &self.profile,
                                drill_kind: &mut self.drill_kind,
                                drill_goal: &mut self.drill_goal,
                                bot_mode: &mut self.bot_mode,
                                rank_tier: &mut self.rank_tier,
                                active_weapon: &mut active_w,
                                armor_rule: &mut self.session.armor_rule,
                                peeker_latency_ms: &mut self.peeker_latency_ms,
                                allow_free_move_hold: &mut self.allow_free_move_hold,
                                advanced_options_open: &mut self.advanced_options_open,
                                drill_pbs: self.lobby_drill_pbs,
                                selected_mode_pb: self.lobby_pb.as_ref(),
                                has_last_report,
                                screen_enter_t,
                                weapon_switched: false,
                                drill_changed: false,
                                config_changed: false,
                            };
                            menu_actions = ui::draw_main_menu(ui.ctx(), &mut mm);
                            weapon_switched |= mm.weapon_switched;
                            drill_changed |= mm.drill_changed;
                            lobby_config_changed |= mm.config_changed;
                            open_last_report |= menu_actions.open_last_report;
                        }
                        AppScreen::Playlists => {
                            menu_actions = draw_playlists_screen(
                                ui.ctx(),
                                &self.profile,
                                has_last_report,
                                screen_enter_t,
                            );
                            open_last_report |= menu_actions.open_last_report;
                        }
                        AppScreen::Paused => {
                            menu_actions = ui::draw_pause_modal(
                                ui.ctx(),
                                &mut self.bot_mode,
                                &mut bot_mode_changed_in_pause,
                                screen_enter_t,
                            );
                        }
                        AppScreen::Settings => {
                            let audio_dev = self.audio.device_name.as_str();
                            let audio_ov = self.audio.overrides_loaded;
                            let prev_prefs = self.prefs;
                            let mut s_mut = SettingsMenuMut {
                                active_tab: &mut self.settings_tab,
                                profile: &self.profile,
                                has_last_report,
                                opened_from_pause,
                                screen_enter_t,
                                prefs: &mut self.prefs,
                                dpi_converter: &mut self.dpi_converter,
                                sens_mapper: &mut self.sens_mapper,
                                crosshair: &mut self.crosshair,
                                crosshair_code_input: &mut self.crosshair_code_input,
                                crosshair_toast: &mut self.crosshair_toast,
                                preview_weapon: active_w,
                                graphics: &mut self.graphics,
                                fps_cap: &mut self.fps_cap,
                                audio_volume: &mut self.audio_volume,
                                audio_muted: &mut self.audio_muted,
                                audio_device_label: audio_dev,
                                audio_overrides_loaded: audio_ov,
                                supports_msaa_2x: supports_2x,
                                supports_msaa_4x: supports_4x,
                                graphics_changed: false,
                                audio_changed: false,
                                test_audio_clip: None,
                                back_requested: false,
                                nav_screen: None,
                                open_last_report: false,
                                quit_app: false,
                            };
                            ui::draw_settings_screen(ui.ctx(), &mut s_mut);
                            graphics_changed |= s_mut.graphics_changed;
                            audio_changed |= s_mut.audio_changed;
                            test_audio_clip = s_mut.test_audio_clip;
                            settings_back_requested = s_mut.back_requested;
                            if let Some(next_nav) = s_mut.nav_screen {
                                menu_actions.nav_screen = Some(next_nav);
                            }
                            open_last_report |= s_mut.open_last_report;
                            menu_actions.quit_app |= s_mut.quit_app;
                            prefs_changed = *s_mut.prefs != prev_prefs;
                        }
                        AppScreen::Career => {
                            menu_actions = draw_career_screen(
                                ui.ctx(),
                                &self.profile,
                                &self.career_overview,
                                &self.masteries,
                                has_last_report,
                                screen_enter_t,
                            );
                            open_last_report |= menu_actions.open_last_report;
                        }
                        AppScreen::PostRunReport => {
                            if let Some(report) = &self.active_report {
                                analytics_action = draw_post_run_report_window(
                                    ui.ctx(),
                                    &mut ReportViewParams {
                                        report,
                                        profile: &self.profile,
                                        history: &self.run_history,
                                        masteries: &self.masteries,
                                        active_tab: &mut self.report_tab,
                                        replay_frames_len: replay_len,
                                        replay_bytes,
                                        current_tick_cursor: self.replay.tick_cursor,
                                        trial_notice: self.trial_notice.as_deref(),
                                        screen_enter_t,
                                        rr_anim_t,
                                    },
                                );
                            }
                        }
                        AppScreen::Replay => {
                            draw_replay_crosshair_trail(
                                ui.ctx(),
                                screen_rect,
                                &self.telemetry.replay_frames,
                                self.replay.tick_cursor,
                                &self.camera,
                                &self.sens_mapper,
                                zoom_factor,
                            );
                            draw_replay_scrubber(
                                ui.ctx(),
                                replay_len,
                                &mut self.replay,
                                &mut analytics_action,
                            );
                        }
                    }

                    if let Some(err) = &self.config_toast {
                        egui::Area::new(egui::Id::unique("toast_banner"))
                            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 52.0))
                            .show(ui.ctx(), |ui| {
                                ui.colored_label(egui::Color32::from_rgb(255, 105, 95), err);
                            });
                    }
                });

                if prefs_changed {
                    Self::apply_weapon_prefs(
                        &mut self.session.weapon,
                        &self.prefs,
                        &self.game_config.weapons,
                    );
                }
                if weapon_switched {
                    self.session
                        .weapon
                        .switch_weapon(active_w, &self.game_config.weapons, true);
                    Self::apply_weapon_prefs(
                        &mut self.session.weapon,
                        &self.prefs,
                        &self.game_config.weapons,
                    );
                    self.viewmodel_anim.reset();
                }
                if graphics_changed {
                    render_ctx.apply_graphics_settings(self.graphics);
                }
                if audio_changed {
                    self.audio.set_volume(self.audio_volume);
                    self.audio.set_muted(self.audio_muted);
                }
                if let Some(clip) = test_audio_clip {
                    self.audio.trigger(clip, 0.85);
                }
                if bot_mode_changed_in_pause {
                    self.session.apply_bot_movement_mode(self.bot_mode);
                }
                self.session.allow_free_move_hold = self.allow_free_move_hold;
                if self.calibration.is_none() {
                    self.session.movement_policy = self
                        .session
                        .kind
                        .default_movement_policy(self.allow_free_move_hold);
                }

                egui_state.handle_platform_output(window, full_output.platform_output);
                let paint_jobs = self
                    .egui_ctx
                    .tessellate(full_output.shapes, pixels_per_point);

                if let Err(err) = render_ctx.render_frame(
                    window,
                    RenderFrameParams {
                        view_proj,
                        viewmodel_proj,
                        camera_pos: eye_pos,
                        batch: &self.scene_batch,
                        paint_jobs: &paint_jobs,
                        textures_delta: &mut full_output.textures_delta,
                        pixels_per_point,
                    },
                ) {
                    self.config_toast = Some(format!("Render recovery: {err}"));
                }

                // State transitions & menu actions (after render_ctx borrow ends)
                if lobby_config_changed {
                    self.refresh_progression_cache();
                }
                if menu_actions.quit_app {
                    event_loop.exit();
                    return;
                }
                if settings_back_requested {
                    let back = self.settings_return_screen;
                    self.set_screen(back);
                } else if let Some(next_nav) = menu_actions.nav_screen {
                    if next_nav == AppScreen::Settings {
                        self.open_settings_from(AppScreen::MainMenu);
                    } else {
                        if next_nav == AppScreen::Career {
                            self.refresh_progression_cache();
                        }
                        self.set_screen(next_nav);
                    }
                } else if menu_actions.open_settings {
                    self.open_settings_from(self.screen);
                } else if open_last_report && self.active_report.is_some() {
                    self.set_screen(AppScreen::PostRunReport);
                } else if menu_actions.start_drill {
                    self.start_selected_drill();
                } else if let Some(pl) = menu_actions.start_playlist {
                    self.start_playlist(pl);
                } else if menu_actions.start_calibration || analytics_action.start_calibration {
                    self.start_calibration();
                } else if menu_actions.start_promotion_trial
                    || analytics_action.start_promotion_trial
                {
                    self.start_promotion_trial();
                } else if menu_actions.resume {
                    self.set_screen(AppScreen::ActiveDrill);
                } else if menu_actions.restart || analytics_action.play_again {
                    self.start_selected_drill();
                } else if menu_actions.finish_and_report {
                    self.finalize_run(RunFinishKind::StandardDrill);
                } else if menu_actions.exit_to_main_menu || analytics_action.back_to_main_menu {
                    self.active_playlist = None;
                    self.calibration = None;
                    self.in_promotion_trial = false;
                    self.refresh_progression_cache();
                    self.set_screen(AppScreen::MainMenu);
                } else if analytics_action.enter_replay && !self.telemetry.replay_frames.is_empty()
                {
                    self.replay.active = true;
                    self.set_screen(AppScreen::Replay);
                } else if analytics_action.exit_replay || analytics_action.close_report {
                    self.replay.active = false;
                    self.replay.playing = false;
                    if self.screen == AppScreen::Replay {
                        self.set_screen(AppScreen::PostRunReport);
                    } else {
                        self.set_screen(AppScreen::MainMenu);
                    }
                } else if analytics_action.start_timed_drill {
                    self.drill_goal = DrillGoal::Timed(60);
                    self.start_selected_drill();
                } else if drill_changed {
                    self.active_playlist = None;
                    self.calibration = None;
                    self.in_promotion_trial = false;
                    self.reset_drill_run(self.drill_kind, self.drill_goal, self.bot_mode);
                    self.refresh_progression_cache();
                }

                if let Some(tick) = analytics_action.jump_to_tick {
                    self.replay.tick_cursor = tick;
                    self.replay.playing = false;
                }

                self.frame_pacer.pace(self.fps_cap);

                self.rendered_frames = self.rendered_frames.saturating_add(1);
                if let Some(limit) = self.smoke_exit_after
                    && self.rendered_frames >= limit
                {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }
}

fn parse_smoke_args() -> (Option<u64>, u64) {
    let mut exit_after = None;
    let mut min_cycles = 0;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--smoke-exit-after"
            && let Some(val) = args.next()
        {
            exit_after = val.parse::<u64>().ok();
        } else if arg == "--smoke-minimize-cycles"
            && let Some(val) = args.next()
        {
            min_cycles = val.parse::<u64>().unwrap_or(0);
        }
    }
    (exit_after, min_cycles)
}

fn main() {
    let (smoke_exit_after, smoke_minimize_cycles) = parse_smoke_args();
    let event_loop = match EventLoop::new() {
        Ok(el) => el,
        Err(err) => {
            eprintln!("Failed to create winit event loop: {err}");
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = App::new(smoke_exit_after, smoke_minimize_cycles);
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("Application loop exited with error: {err}");
    }
}
