use egui::{Align2, Color32, CornerRadius, FontFamily, FontId, Id, LayerId, Order, Pos2, Rect, Stroke, Vec2b};
use egui_plot::{Bar, BarChart, HLine, Line, Plot, PlotPoints, Points, Polygon, Text as PlotText, VLine};

use crate::analytics::{PostRunReport, ReplayTickFrame};
use crate::input::{CameraController, SensitivityMapper};
use crate::progression::{
    CareerOverview, PlayerProfile, PromotionTrialGate, RunHistoryEntry, WeaponMasteryInfo,
};
use crate::sim::tick::TICK_DT_F32;
use crate::ui::{MenuFlowActions, TopNavTab, draw_top_nav_bar, theme};

/// Active tab inside the Post-Run Diagnostic Report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReportTab {
    #[default]
    Charts,
    Heatmap,
    Replay,
}

/// Interactive actions returned from the Post-Run Diagnostic / Progression UI.
#[derive(Debug, Clone, Default)]
pub struct AnalyticsUiAction {
    pub close_report: bool,
    pub play_again: bool,
    pub back_to_main_menu: bool,
    pub enter_replay: bool,
    pub exit_replay: bool,
    pub jump_to_tick: Option<usize>,
    pub start_calibration: bool,
    pub start_promotion_trial: bool,
    pub start_timed_drill: bool,
}

pub struct ReplayPlaybackState {
    pub active: bool,
    pub playing: bool,
    pub speed: f32,
    pub tick_cursor: usize,
    pub tick_accum: f32,
}

impl Default for ReplayPlaybackState {
    fn default() -> Self {
        Self {
            active: false,
            playing: false,
            speed: 1.0,
            tick_cursor: 0,
            tick_accum: 0.0,
        }
    }
}

/// Renders the 128-tick crosshair path trail projected onto the viewport during replay playback.
pub fn draw_replay_crosshair_trail(
    ctx: &egui::Context,
    screen_rect: Rect,
    frames: &[ReplayTickFrame],
    cursor: usize,
    camera: &CameraController,
    mapper: &SensitivityMapper,
    zoom_factor: f64,
) {
    if frames.is_empty() || cursor >= frames.len() {
        return;
    }
    let painter = ctx.layer_painter(LayerId::new(Order::Background, Id::unique("replay_trail")));
    let aspect = (screen_rect.width() / screen_rect.height().max(1.0)).max(0.1);
    let curr_eye = glam::Vec3::from_array(frames[cursor].player_eye);
    let view = camera.view_matrix(curr_eye, 0.0, 0.0);
    let proj = camera.projection_matrix(mapper, aspect, zoom_factor, 0.05, 180.0);
    let vp = proj * view;

    let start = cursor.saturating_sub(64);
    let mut prev_pt: Option<Pos2> = None;
    for (offset, frame) in frames[start..=cursor].iter().enumerate() {
        let yaw_r = f64::from(frame.yaw_deg).to_radians();
        let pitch_r = f64::from(frame.pitch_deg).to_radians();
        let dir = glam::Vec3::new(
            (yaw_r.sin() * pitch_r.cos()) as f32,
            pitch_r.sin() as f32,
            (-yaw_r.cos() * pitch_r.cos()) as f32,
        );
        let world_pt = curr_eye + dir * 20.0;
        let clip = vp * glam::Vec4::new(world_pt.x, world_pt.y, world_pt.z, 1.0);
        if clip.w <= 0.05 {
            prev_pt = None;
            continue;
        }
        let ndc = clip.truncate() / clip.w;
        let sx = screen_rect.left() + (ndc.x * 0.5 + 0.5) * screen_rect.width();
        let sy = screen_rect.top() + (0.5 - ndc.y * 0.5) * screen_rect.height();
        let pt = Pos2::new(sx, sy);
        if let Some(p0) = prev_pt {
            let t = (offset as f32) / 64.0;
            let alpha = (t * 210.0).clamp(25.0, 220.0) as u8;
            painter.line_segment(
                [p0, pt],
                Stroke::new(2.0, Color32::from_rgba_unmultiplied(80, 235, 255, alpha)),
            );
        }
        if (frame.shot_flags & 1) != 0 {
            let col = if (frame.shot_flags & (1 << 2)) != 0 {
                theme::ACCENT_RED
            } else {
                theme::ACCENT_AMBER
            };
            painter.circle_filled(pt, 4.0, col);
        }
        prev_pt = Some(pt);
    }
}

/// Renders the bottom replay timeline scrubber when viewing a recorded 128-tick replay.
pub fn draw_replay_scrubber(
    ctx: &egui::Context,
    frames_len: usize,
    replay: &mut ReplayPlaybackState,
    action: &mut AnalyticsUiAction,
) {
    let max_idx = frames_len.saturating_sub(1);
    egui::Window::new("128-Tick Replay Viewer")
        .frame(theme::card_frame())
        .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -76.0))
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let label = if replay.playing { "Pause" } else { "Play" };
                if theme::subtle_button(ui, "rep_play", label, egui::vec2(70.0, 26.0)) {
                    replay.playing = !replay.playing;
                }
                let spd_items = [(0.25_f32, "0.25x"), (0.5, "0.5x"), (1.0, "1.0x")];
                theme::segmented_bar(ui, "rep_speed", &spd_items, &mut replay.speed, 26.0);
                let time_s = replay.tick_cursor as f32 * TICK_DT_F32;
                let total_s = max_idx as f32 * TICK_DT_F32;
                ui.label(
                    egui::RichText::new(format!(
                        "Tick {}/{} ({time_s:.2}s / {total_s:.2}s)",
                        replay.tick_cursor, max_idx
                    ))
                    .monospace()
                    .size(11.5)
                    .color(theme::TEXT_MUTED),
                );
                if theme::subtle_button(ui, "rep_exit", "Exit Replay", egui::vec2(96.0, 26.0)) {
                    action.exit_replay = true;
                }
            });
            ui.add(
                egui::Slider::new(&mut replay.tick_cursor, 0..=max_idx.max(1))
                    .show_value(false),
            );
        });
}

/// Parameters passed to the minimalist Post-Run Diagnostic window.
pub struct ReportViewParams<'a> {
    pub report: &'a PostRunReport,
    pub profile: &'a PlayerProfile,
    pub history: &'a [RunHistoryEntry],
    pub masteries: &'a [WeaponMasteryInfo],
    pub active_tab: &'a mut ReportTab,
    pub replay_frames_len: usize,
    pub replay_bytes: usize,
    pub current_tick_cursor: usize,
    pub trial_notice: Option<&'a str>,
    pub screen_enter_t: f32,
    pub rr_anim_t: f32,
}

fn draw_rr_progress_bar(ui: &mut egui::Ui, frac: f32, label: &str) {
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 18.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), theme::CTRL_IDLE_BG);
    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, theme::CARD_BORDER), egui::StrokeKind::Inside);
    let fill_w = rect.width() * frac.clamp(0.0, 1.0);
    if fill_w > 1.0 {
        p.rect_filled(
            Rect::from_min_size(rect.min, egui::vec2(fill_w, rect.height())),
            CornerRadius::same(4),
            theme::ACCENT_RED,
        );
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(11.0, FontFamily::Monospace),
        theme::TEXT_PRIMARY,
    );
}

fn draw_pillar_bar(ui: &mut egui::Ui, name: &str, val: f32) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("{name:<14}"))
                .monospace()
                .size(11.5)
                .color(theme::TEXT_MUTED),
        );
        let w = (ui.available_width() - 4.0).max(80.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 12.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(3), theme::CTRL_IDLE_BG);
        let frac = (val / 100.0).clamp(0.0, 1.0);
        if frac > 0.01 {
            p.rect_filled(
                Rect::from_min_size(rect.min, egui::vec2(rect.width() * frac, rect.height())),
                CornerRadius::same(3),
                theme::SEL_BORDER,
            );
        }
        p.text(
            Pos2::new(rect.right() - 6.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("{val:.0}"),
            FontId::new(10.0, FontFamily::Monospace),
            theme::TEXT_PRIMARY,
        );
    });
}

/// Renders the minimalist Aimlabs-style Post-Run Report (120 ms slide-in, 0.45 s ease-out RR bar, 3 equal tabs).
pub fn draw_post_run_report_window(
    ctx: &egui::Context,
    params: &mut ReportViewParams<'_>,
) -> AnalyticsUiAction {
    let report = params.report;
    let profile = params.profile;
    let history = params.history;
    let masteries = params.masteries;
    let replay_frames_len = params.replay_frames_len;
    let replay_bytes = params.replay_bytes;
    let current_tick_cursor = params.current_tick_cursor;
    let trial_notice = params.trial_notice;
    let mut action = AnalyticsUiAction::default();

    theme::draw_backdrop(ctx, theme::backdrop_scrim());
    let enter_e = theme::ease_out_cubic(params.screen_enter_t);
    let slide_y = (1.0 - enter_e) * 6.0;

    egui::Window::new("POST-RUN DIAGNOSTIC REPORT")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(theme::card_frame())
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, slide_y))
        .fixed_size(egui::vec2(1020.0, 650.0))
        .show(ctx, |ui| {
            ui.multiply_opacity(enter_e.clamp(0.15, 1.0));
            ui.spacing_mut().item_spacing.y = 12.0;

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("POST-RUN REPORT")
                        .size(20.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(format!("{} · {}", report.goal_label, report.bot_mode_label))
                        .size(12.5)
                        .monospace()
                        .color(theme::TEXT_MUTED),
                );
                if !profile.calibrated
                    && theme::subtle_button(ui, "rep_cal", "3-Min Calibration", egui::vec2(130.0, 30.0))
                {
                    action.start_calibration = true;
                }
                if let Some(target) = profile.pending_trial_target_rank {
                    let gate = PromotionTrialGate::for_target_rank(target);
                    ui.colored_label(
                        theme::ACCENT_AMBER,
                        format!(
                            "TRIAL READY (HS>={:.0}% · Move<={:.0}% · TTK<={:.0}ms)",
                            gate.min_hs_pct, gate.max_move_err_pct, gate.max_median_ttk_ms
                        ),
                    );
                    if theme::subtle_button(ui, "rep_trial", "Launch Trial", egui::vec2(104.0, 30.0)) {
                        action.start_promotion_trial = true;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::subtle_button(ui, "rep_menu", "Main Menu", egui::vec2(108.0, 34.0)) {
                        action.back_to_main_menu = true;
                        action.close_report = true;
                    }
                    if theme::primary_cta_button(ui, "rep_again", "PLAY AGAIN", egui::vec2(124.0, 34.0)) {
                        action.play_again = true;
                    }
                });
            });

            if let Some(msg) = trial_notice {
                ui.colored_label(theme::ACCENT_MINT, msg);
            }

            // Hero Metrics Strip (5 equal columns, zero horizontal_wrapped)
            let pb_sign = if report.pb_delta >= 0 { "+" } else { "" };
            ui.columns(5, |cols| {
                theme::sub_card_frame().show(&mut cols[0], |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(theme::format_commas_i32(report.score))
                                .size(20.0)
                                .monospace()
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        );
                        if report.pb_delta > 0 && report.score > 0 {
                            ui.colored_label(theme::ACCENT_AMBER, "PB");
                        }
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "Score ({pb_sign}{} vs PB)",
                            theme::format_commas_i32(report.pb_delta)
                        ))
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                    );
                });

                theme::sub_card_frame().show(&mut cols[1], |ui| {
                    ui.label(
                        egui::RichText::new(format!("{:.1}%", report.overall_accuracy_pct))
                            .size(20.0)
                            .monospace()
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(format!("1st-Bullet HS {:.1}%", report.first_bullet_hs_pct))
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                });

                theme::sub_card_frame().show(&mut cols[2], |ui| {
                    ui.label(
                        egui::RichText::new(format!("{:.1}% HS", report.headshot_pct))
                            .size(20.0)
                            .monospace()
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{} hits · KPS {:.2} · {:.1}s",
                            report.shots_hit, report.kps, report.duration_sec
                        ))
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                    );
                });

                theme::sub_card_frame().show(&mut cols[3], |ui| {
                    ui.label(
                        egui::RichText::new(format!("{:.0} ms", report.median_ttk_ms))
                            .size(20.0)
                            .monospace()
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "P90 {:.0} ms · {}",
                            report.p90_ttk_ms,
                            report.speed_precision_bias_label()
                        ))
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                    );
                });

                theme::sub_card_frame().show(&mut cols[4], |ui| {
                    ui.label(
                        egui::RichText::new(format!("{:.1}% DZ", report.deadzone_discipline_pct))
                            .size(20.0)
                            .monospace()
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "Path {:.1}% · Flick {:.2}°",
                            report.path_efficiency_pct, report.mean_flick_err_deg
                        ))
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                    );
                });
            });

            // Rank Progression Card + 5 Pillars (0.45 s ease-out RR bar animation)
            theme::sub_card_frame().show(ui, |ui| {
                ui.columns(2, |cols| {
                    cols[0].vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(profile.rank_name())
                                    .size(18.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            );
                            if report.ranked_run {
                                let rr_sign = if report.rr_delta >= 0 { "+" } else { "" };
                                let col = if report.rr_delta >= 0 {
                                    theme::ACCENT_MINT
                                } else {
                                    theme::ACCENT_RED
                                };
                                ui.colored_label(
                                    col,
                                    egui::RichText::new(format!(
                                        "{} -> {} ({rr_sign}{} RR) · +{} XP",
                                        report.rr_before, report.rr_after, report.rr_delta, report.xp_gained
                                    ))
                                    .monospace(),
                                );
                            } else {
                                ui.colored_label(
                                    theme::ACCENT_AMBER,
                                    "UNRANKED RUN (Endless — RR unchanged)",
                                );
                            }
                        });

                        // Smooth 0.45 s ease-out interpolation from rr_before -> rr_after
                        let rr_ease = theme::ease_out_cubic(params.rr_anim_t);
                        let start_rr = f32::from(report.rr_before);
                        let target_rr = if !report.ranked_run {
                            start_rr
                        } else if report.rr_delta > 0 && report.rr_after < report.rr_before {
                            100.0 + f32::from(report.rr_after)
                        } else if report.rr_delta < 0 && report.rr_after > report.rr_before {
                            f32::from(report.rr_after) - 100.0
                        } else {
                            f32::from(report.rr_after)
                        };
                        let raw_anim_rr = start_rr + (target_rr - start_rr) * rr_ease;
                        let wrapped_rr = raw_anim_rr.rem_euclid(100.0);
                        let display_rr = if raw_anim_rr >= 100.0 && report.rr_after == 100 {
                            100.0
                        } else {
                            wrapped_rr
                        };
                        draw_rr_progress_bar(
                            ui,
                            display_rr / 100.0,
                            &format!("{:.0} / 100 RR  ·  Lv. {}", display_rr.round(), profile.level),
                        );

                        if let Some(m) = masteries.first() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} Mastery Lv. {} ({} XP)",
                                    m.weapon, m.level, m.xp
                                ))
                                .size(11.5)
                                .color(theme::TEXT_MUTED),
                            );
                        }
                    });

                    cols[1].vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 5.0;
                        let p_names = ["1st-Bullet HS", "Micro-Flick", "Deadzone", "Peek TTK", "Path Eff"];
                        for (idx, name) in p_names.iter().enumerate() {
                            draw_pillar_bar(ui, name, report.pillar_scores[idx].clamp(0.0, 100.0));
                        }
                    });
                });
            });

            // 3 Equal-Width Tabs (Charts | Heatmap | Replay)
            let tabs = [
                (ReportTab::Charts, "Charts"),
                (ReportTab::Heatmap, "Heatmap"),
                (ReportTab::Replay, "Replay & History"),
            ];
            theme::segmented_bar(ui, "report_tabs", &tabs, params.active_tab, 30.0);

            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| match *params.active_tab {
                ReportTab::Charts => {
                    let current_time_s = f64::from(current_tick_cursor as f32 * TICK_DT_F32);
                    ui.columns(2, |cols| {
                        cols[0].label(egui::RichText::new("Pace & Choke Detector (KPS vs Time)").size(11.5).color(theme::TEXT_MUTED));
                        let pace_resp = Plot::new("pace_plot")
                            .height(132.0)
                            .allow_drag(Vec2b::FALSE)
                            .allow_zoom(Vec2b::FALSE)
                            .show(&mut cols[0], |plot_ui| {
                                plot_ui.line(
                                    Line::new("Rolling KPS", PlotPoints::from(report.pace_series.clone()))
                                        .color(theme::ACCENT_MINT),
                                );
                                if !report.choke_windows.is_empty() {
                                    plot_ui.points(
                                        Points::new(
                                            "Choke Drop-off",
                                            PlotPoints::from(report.choke_windows.clone()),
                                        )
                                        .color(theme::ACCENT_RED)
                                        .radius(5.0),
                                    );
                                }
                                plot_ui.vline(
                                    VLine::new("Replay Cursor", current_time_s)
                                        .color(Color32::from_rgba_unmultiplied(241, 245, 249, 100)),
                                );
                            });
                        if pace_resp.response.clicked()
                            && let Some(pos) = pace_resp.response.interact_pointer_pos()
                        {
                            let pt = pace_resp.transform.value_from_position(pos);
                            let tick = (pt.x.max(0.0) / f64::from(TICK_DT_F32)).round() as usize;
                            action.jump_to_tick = Some(tick.min(replay_frames_len.saturating_sub(1)));
                            action.enter_replay = true;
                        }

                        cols[1].label(egui::RichText::new("Flick Direction Error (Signed Yaw Bias deg)").size(11.5).color(theme::TEXT_MUTED));
                        let flick_pts: Vec<[f64; 2]> =
                            report.flick_error_series.iter().map(|&(_, t, e)| [t, e]).collect();
                        let flick_resp = Plot::new("flick_err_plot")
                            .height(132.0)
                            .allow_drag(Vec2b::FALSE)
                            .allow_zoom(Vec2b::FALSE)
                            .show(&mut cols[1], |plot_ui| {
                                plot_ui.hline(HLine::new("Center", 0.0).color(theme::TEXT_META));
                                plot_ui.points(
                                    Points::new("Yaw Err (°)", PlotPoints::from(flick_pts))
                                        .color(theme::ACCENT_AMBER)
                                        .radius(3.8),
                                );
                            });
                        if flick_resp.response.clicked()
                            && let Some(pos) = flick_resp.response.interact_pointer_pos()
                        {
                            let pt = flick_resp.transform.value_from_position(pos);
                            if let Some(&(tick, _, _)) = report
                                .flick_error_series
                                .iter()
                                .min_by(|a, b| (a.1 - pt.x).abs().total_cmp(&(b.1 - pt.x).abs()))
                            {
                                action.jump_to_tick =
                                    Some((tick as usize).min(replay_frames_len.saturating_sub(1)));
                                action.enter_replay = true;
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.columns(2, |cols| {
                        cols[0].label(egui::RichText::new("Click Timing (ms on Head before Shot)").size(11.5).color(theme::TEXT_MUTED));
                        let ct_pts: Vec<[f64; 2]> =
                            report.click_timing_series.iter().map(|&(_, t, c)| [t, c]).collect();
                        let ct_resp = Plot::new("click_timing_plot")
                            .height(132.0)
                            .allow_drag(Vec2b::FALSE)
                            .allow_zoom(Vec2b::FALSE)
                            .show(&mut cols[0], |plot_ui| {
                                plot_ui.points(
                                    Points::new("Click ms", PlotPoints::from(ct_pts))
                                        .color(Color32::from_rgb(95, 185, 255))
                                        .radius(4.0),
                                );
                            });
                        if ct_resp.response.clicked()
                            && let Some(pos) = ct_resp.response.interact_pointer_pos()
                        {
                            let pt = ct_resp.transform.value_from_position(pos);
                            if let Some(&(tick, _, _)) = report
                                .click_timing_series
                                .iter()
                                .min_by(|a, b| (a.1 - pt.x).abs().total_cmp(&(b.1 - pt.x).abs()))
                            {
                                action.jump_to_tick =
                                    Some((tick as usize).min(replay_frames_len.saturating_sub(1)));
                                action.enter_replay = true;
                            }
                        }

                        cols[1].label(
                            egui::RichText::new(format!(
                                "TTK Distribution (P50: {:.0} ms | P90: {:.0} ms)",
                                report.p50_ttk_ms, report.p90_ttk_ms
                            ))
                            .size(11.5)
                            .color(theme::TEXT_MUTED),
                        );
                        let bars: Vec<Bar> = report
                            .ttk_histogram_bins
                            .iter()
                            .enumerate()
                            .map(|(i, (_, count))| Bar::new(i as f64, *count).width(0.65))
                            .collect();
                        Plot::new("ttk_hist_plot")
                            .height(132.0)
                            .allow_drag(Vec2b::FALSE)
                            .allow_zoom(Vec2b::FALSE)
                            .show(&mut cols[1], |plot_ui| {
                                plot_ui.bar_chart(
                                    BarChart::new("TTK Bins", bars)
                                        .color(Color32::from_rgb(130, 145, 255)),
                                );
                            });
                    });
                }
                ReportTab::Heatmap => {
                    ui.columns(2, |cols| {
                        cols[0].label(egui::RichText::new("5-Pillar Mechanical Radar").size(12.5).strong());
                        draw_pillar_radar(&mut cols[0], &report.pillar_scores);
                        cols[1].label(egui::RichText::new("1:1 Agent Silhouette Impact Heatmap").size(12.5).strong());
                        draw_silhouette_heatmap(&mut cols[1], &report.silhouette_impacts);
                    });
                }
                ReportTab::Replay => {
                    let replay_kb = replay_bytes as f32 / 1024.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "128-Tick Buffer: {replay_frames_len} ticks ({replay_kb:.1} KB)"
                            ))
                            .monospace()
                            .color(theme::TEXT_MUTED),
                        );
                        if replay_frames_len > 0
                            && theme::subtle_button(ui, "rep_open_3d", "Launch 3D Replay Viewer", egui::vec2(176.0, 28.0))
                        {
                            action.enter_replay = true;
                        }
                    });
                    ui.separator();
                    ui.label(egui::RichText::new("RECENT RUNS").size(11.0).strong().color(theme::TEXT_META));
                    for entry in history.iter().take(6) {
                        ui.label(
                            egui::RichText::new(format!(
                                "#{} {} [{} · {} · {}]  Score {}  ·  Acc {:.0}%  ·  HS {:.0}%  ·  {:+} RR",
                                entry.id,
                                entry.drill_kind,
                                entry.goal_key,
                                entry.bot_mode,
                                entry.weapon,
                                theme::format_commas_i32(entry.score),
                                entry.accuracy_pct,
                                entry.hs_pct,
                                entry.rr_delta
                            ))
                            .monospace()
                            .size(11.5)
                            .color(theme::TEXT_MUTED),
                        );
                    }
                }
            });
        });

    action
}

/// Renders the dedicated Career Overview & Personal Best history screen (`AppScreen::Career`) inside the shared top-nav shell.
pub fn draw_career_screen(
    ctx: &egui::Context,
    profile: &PlayerProfile,
    career: &CareerOverview,
    masteries: &[WeaponMasteryInfo],
    has_last_report: bool,
    screen_enter_t: f32,
) -> MenuFlowActions {
    let mut actions = MenuFlowActions::default();
    theme::draw_backdrop(ctx, theme::backdrop_scrim());
    draw_top_nav_bar(ctx, TopNavTab::Career, profile, has_last_report, &mut actions);

    let screen_rect = ctx.content_rect();
    let enter_e = theme::ease_out_cubic(screen_enter_t);
    let slide_y = (1.0 - enter_e) * 6.0;
    let outer_w = (screen_rect.width() - 48.0).clamp(640.0, 980.0);
    let top_y = screen_rect.top() + 76.0 + slide_y;

    egui::Area::new(Id::unique("career_workspace"))
        .fixed_pos(Pos2::new(screen_rect.center().x - outer_w * 0.5, top_y))
        .show(ctx, |ui| {
            ui.set_min_width(outer_w);
            ui.set_max_width(outer_w);
            ui.multiply_opacity(enter_e.clamp(0.15, 1.0));

            theme::card_frame().show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("CAREER PROGRESSION")
                            .size(18.0)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  ·  {} / 100 RR  ·  Account Lv. {}",
                                profile.rank_name(),
                                profile.rr,
                                profile.level
                            ))
                            .monospace()
                            .size(13.0)
                            .color(theme::ACCENT_MINT),
                        );
                    });
                });

                ui.columns(2, |cols| {
                    cols[0].vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.label(egui::RichText::new("MECHANICAL PILLARS").size(11.0).strong().color(theme::TEXT_META));
                        let p_names = [
                            "1st-Bullet HS",
                            "Micro-Flick",
                            "Deadzone",
                            "Peek TTK",
                            "Path Eff",
                        ];
                        for (i, name) in p_names.iter().enumerate() {
                            draw_pillar_bar(ui, name, career.pillar_averages[i].clamp(0.0, 100.0));
                        }

                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("WEAPON MASTERY").size(11.0).strong().color(theme::TEXT_META));
                        if masteries.is_empty() {
                            ui.label(egui::RichText::new("Complete a scored drill to level weapon mastery.").color(theme::TEXT_MUTED));
                        } else {
                            for m in masteries {
                                let req = PlayerProfile::xp_for_next_level(m.level).max(1);
                                let frac = (m.xp as f32 / req as f32).clamp(0.0, 1.0);
                                draw_pillar_bar(ui, &format!("{} Lv.{}", m.weapon, m.level), frac * 100.0);
                            }
                        }
                    });

                    cols[1].vertical(|ui| {
                        ui.label(egui::RichText::new("RECENT SCORE TREND").size(11.0).strong().color(theme::TEXT_META));
                        let trend_pts: Vec<[f64; 2]> = career
                            .recent_runs
                            .iter()
                            .rev()
                            .enumerate()
                            .map(|(i, r)| [i as f64 + 1.0, f64::from(r.score)])
                            .collect();
                        Plot::new("career_score_trend")
                            .height(170.0)
                            .allow_drag(Vec2b::FALSE)
                            .allow_zoom(Vec2b::FALSE)
                            .show(ui, |plot_ui| {
                                plot_ui.line(
                                    Line::new("Score", PlotPoints::from(trend_pts))
                                        .color(theme::ACCENT_MINT),
                                );
                            });
                    });
                });

                ui.separator();
                ui.columns(2, |cols| {
                    cols[0].vertical(|ui| {
                        ui.label(egui::RichText::new("PERSONAL BESTS (MODE · GOAL · BOTS)").size(11.0).strong().color(theme::TEXT_META));
                        egui::ScrollArea::vertical().id_salt("pb_scroll").max_height(180.0).show(ui, |ui| {
                            if career.personal_bests.is_empty() {
                                ui.label(egui::RichText::new("No scored runs recorded yet.").color(theme::TEXT_MUTED));
                            } else {
                                for pb in &career.personal_bests {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} [{} · {}]  ->  PB {}  ·  {:.1}%  ·  {:.2} KPS",
                                            pb.drill_kind,
                                            pb.goal_key,
                                            pb.bot_mode,
                                            theme::format_commas_i32(pb.best_score),
                                            pb.best_accuracy_pct,
                                            pb.best_kps
                                        ))
                                        .monospace()
                                        .size(11.5)
                                        .color(theme::TEXT_MUTED),
                                    );
                                }
                            }
                        });
                    });

                    cols[1].vertical(|ui| {
                        ui.label(egui::RichText::new("MATCH HISTORY").size(11.0).strong().color(theme::TEXT_META));
                        egui::ScrollArea::vertical().id_salt("hist_scroll").max_height(180.0).show(ui, |ui| {
                            if career.recent_runs.is_empty() {
                                ui.label(egui::RichText::new("No recent runs recorded yet.").color(theme::TEXT_MUTED));
                            } else {
                                for entry in &career.recent_runs {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "#{} {} [{} · {} · {}] {} · HS {:.0}% · {:+} RR",
                                            entry.id,
                                            entry.drill_kind,
                                            entry.goal_key,
                                            entry.bot_mode,
                                            entry.weapon,
                                            theme::format_commas_i32(entry.score),
                                            entry.hs_pct,
                                            entry.rr_delta
                                        ))
                                        .monospace()
                                        .size(11.5)
                                        .color(theme::TEXT_MUTED),
                                    );
                                }
                            }
                        });
                    });
                });
            });
        });

    actions
}

fn draw_pillar_radar(ui: &mut egui::Ui, pillars: &[f32; 5]) {
    let labels = ["1st-HS", "Micro", "Deadzone", "PeekTTK", "PathEff"];
    Plot::new("pillar_radar")
        .height(210.0)
        .data_aspect(1.0)
        .show_axes(Vec2b::FALSE)
        .show_grid(Vec2b::FALSE)
        .allow_drag(Vec2b::FALSE)
        .allow_zoom(Vec2b::FALSE)
        .show(ui, |plot_ui| {
            for ring in [0.25_f64, 0.50, 0.75, 1.0] {
                let pts: Vec<[f64; 2]> = (0..5)
                    .map(|i| {
                        let a = std::f64::consts::FRAC_PI_2
                            + (i as f64) * (std::f64::consts::TAU / 5.0);
                        [ring * a.cos(), ring * a.sin()]
                    })
                    .collect();
                plot_ui.polygon(
                    Polygon::new(format!("Ring{ring}"), PlotPoints::from(pts))
                        .stroke(Stroke::new(1.0, theme::SEL_BORDER))
                        .fill_color(Color32::TRANSPARENT),
                );
            }
            let val_pts: Vec<[f64; 2]> = (0..5)
                .map(|i| {
                    let a = std::f64::consts::FRAC_PI_2
                        + (i as f64) * (std::f64::consts::TAU / 5.0);
                    let r = f64::from((pillars[i] / 100.0).clamp(0.05, 1.0));
                    [r * a.cos(), r * a.sin()]
                })
                .collect();
            plot_ui.polygon(
                Polygon::new("Pillars", PlotPoints::from(val_pts))
                    .stroke(Stroke::new(2.0, theme::ACCENT_MINT))
                    .fill_color(theme::scale_alpha(theme::ACCENT_MINT, 0.2)),
            );
            for (i, &lbl) in labels.iter().enumerate() {
                let a = std::f64::consts::FRAC_PI_2
                    + (i as f64) * (std::f64::consts::TAU / 5.0);
                plot_ui.text(
                    PlotText::new(
                        lbl,
                        [1.18 * a.cos(), 1.18 * a.sin()].into(),
                        format!("{lbl} {:.0}", pillars[i]),
                    )
                    .color(theme::TEXT_PRIMARY),
                );
            }
        });
}

fn draw_silhouette_heatmap(ui: &mut egui::Ui, impacts: &[([f32; 2], bool)]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(220.0, 210.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(6), theme::CTRL_IDLE_BG);

    let cx = rect.center().x;
    let bot_y = rect.bottom() - 10.0;
    let h = rect.height() - 20.0;
    let w_scale = 52.0;
    let sil_col = theme::SEL_BG;

    p.circle_filled(Pos2::new(cx, bot_y - h * 0.91), h * 0.065, sil_col);
    p.rect_filled(
        Rect::from_center_size(
            Pos2::new(cx, bot_y - h * 0.64),
            egui::vec2(w_scale * 1.15, h * 0.34),
        ),
        CornerRadius::same(4),
        sil_col,
    );
    p.rect_filled(
        Rect::from_center_size(
            Pos2::new(cx - w_scale * 0.78, bot_y - h * 0.63),
            egui::vec2(w_scale * 0.32, h * 0.30),
        ),
        CornerRadius::same(3),
        sil_col,
    );
    p.rect_filled(
        Rect::from_center_size(
            Pos2::new(cx + w_scale * 0.78, bot_y - h * 0.63),
            egui::vec2(w_scale * 0.32, h * 0.30),
        ),
        CornerRadius::same(3),
        sil_col,
    );
    p.rect_filled(
        Rect::from_center_size(
            Pos2::new(cx - w_scale * 0.30, bot_y - h * 0.24),
            egui::vec2(w_scale * 0.42, h * 0.44),
        ),
        CornerRadius::same(3),
        sil_col,
    );
    p.rect_filled(
        Rect::from_center_size(
            Pos2::new(cx + w_scale * 0.30, bot_y - h * 0.24),
            egui::vec2(w_scale * 0.42, h * 0.44),
        ),
        CornerRadius::same(3),
        sil_col,
    );

    for &(uv, is_hs) in impacts {
        let px = cx + uv[0].clamp(-1.0, 1.0) * w_scale;
        let py = bot_y - uv[1].clamp(0.0, 1.0) * h;
        let col = if is_hs {
            theme::ACCENT_RED
        } else {
            theme::ACCENT_MINT
        };
        p.circle_filled(Pos2::new(px, py), 3.2, col);
    }
}
