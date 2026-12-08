pub mod analytics_ui;

use egui::{Align2, Color32, CornerRadius, FontFamily, FontId, Id, LayerId, Order, Pos2, Rect, Stroke, UiBuilder};

use crate::audio::SoundClipId;
use crate::crosshair::{self, CrosshairErrorState, ValorantCrosshair};
use crate::input::{CrossDeviceDpiConfig, SensitivityMapper};
use crate::progression::{ModePersonalBest, PlayerProfile};
use crate::render::{
    EnemyHighlightColor, GraphicsSettings, MsaaMode, PresentModeSetting, RenderScale, ShadowMode,
};
use crate::sim::bot_ai::{BotMovementMode, RankTierBand};
use crate::sim::scenarios::{
    AngleHoldPreset, DrillGoal, DrillKind, DrillMetrics, GridshotVariant, ScoreEventKind,
    WarmupPlaylistPreset,
};
use crate::sim::tick::FpsCap;
use crate::sim::weapons::{ArmorRule, ShootingErrorRing, WeaponId};

/// Shared 60-30-10 dark tactical design tokens and zero-clutter layout helpers.
pub mod theme {
    use egui::{
        Align2, Color32, CornerRadius, FontFamily, FontId, Id, LayerId, Order, Pos2, Rect, Sense,
        Stroke,
    };

    use crate::sim::weapons::WeaponId;

    #[must_use]
    pub fn backdrop_scrim() -> Color32 {
        Color32::from_rgba_unmultiplied(11, 14, 20, 232)
    }

    #[must_use]
    pub fn modal_scrim() -> Color32 {
        Color32::from_rgba_unmultiplied(8, 10, 15, 190)
    }

    #[must_use]
    pub fn hud_pill_bg() -> Color32 {
        Color32::from_rgba_unmultiplied(11, 14, 20, 195)
    }

    pub const NAV_BG: Color32 = Color32::from_rgb(14, 18, 26);
    pub const NAV_BORDER: Color32 = Color32::from_rgb(30, 37, 52);
    pub const CARD_BG: Color32 = Color32::from_rgb(19, 23, 32);
    pub const CARD_BORDER: Color32 = Color32::from_rgb(34, 41, 56);
    pub const SEL_BG: Color32 = Color32::from_rgb(28, 35, 50);
    pub const SEL_BORDER: Color32 = Color32::from_rgb(58, 70, 92);
    pub const CTRL_IDLE_BG: Color32 = Color32::from_rgb(15, 19, 27);
    pub const ACCENT_RED: Color32 = Color32::from_rgb(255, 70, 85);
    pub const ACCENT_RED_HOVER: Color32 = Color32::from_rgb(255, 90, 103);
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(139, 149, 167);
    pub const TEXT_META: Color32 = Color32::from_rgb(85, 96, 112);
    pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
    pub const ACCENT_MINT: Color32 = Color32::from_rgb(80, 235, 180);

    #[must_use]
    pub fn ease_out_cubic(t: f32) -> f32 {
        let clamped = t.clamp(0.0, 1.0);
        1.0 - (1.0 - clamped).powi(3)
    }

    #[must_use]
    pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
        let k = t.clamp(0.0, 1.0);
        Color32::from_rgba_unmultiplied(
            (f32::from(a.r()) + (f32::from(b.r()) - f32::from(a.r())) * k).round() as u8,
            (f32::from(a.g()) + (f32::from(b.g()) - f32::from(a.g())) * k).round() as u8,
            (f32::from(a.b()) + (f32::from(b.b()) - f32::from(a.b())) * k).round() as u8,
            (f32::from(a.a()) + (f32::from(b.a()) - f32::from(a.a())) * k).round() as u8,
        )
    }

    #[must_use]
    pub fn scale_alpha(col: Color32, alpha_scale: f32) -> Color32 {
        let a = (f32::from(col.a()) * alpha_scale.clamp(0.0, 1.0)).round() as u8;
        Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a)
    }

    #[must_use]
    pub fn format_commas_i32(val: i32) -> String {
        let abs = val.unsigned_abs().to_string();
        let bytes = abs.as_bytes();
        let mut out = String::with_capacity(abs.len() + 4);
        if val < 0 {
            out.push('-');
        }
        for (i, &b) in bytes.iter().enumerate() {
            if i > 0 && (bytes.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(char::from(b));
        }
        out
    }

    pub fn card_frame() -> egui::Frame {
        egui::Frame::new()
            .fill(CARD_BG)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(20))
    }

    pub fn sub_card_frame() -> egui::Frame {
        egui::Frame::new()
            .fill(CTRL_IDLE_BG)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(14))
    }

    /// Equal-width single-line segmented selector bar with 90 ms smooth fill/border interpolation
    /// and a crisp 2px bottom accent underline on the active option (never solid bright red).
    pub fn segmented_bar<T: Copy + PartialEq>(
        ui: &mut egui::Ui,
        id_salt: &str,
        items: &[(T, &str)],
        current: &mut T,
        height: f32,
    ) -> bool {
        if items.is_empty() {
            return false;
        }
        let mut changed = false;
        let gap = 6.0_f32;
        let avail_w = ui.available_width().max(120.0);
        let n = items.len() as f32;
        let cell_w = ((avail_w - gap * (n - 1.0)) / n).max(36.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (idx, &(val, label)) in items.iter().enumerate() {
                let selected = *current == val;
                let resp = ui.add_sized(egui::vec2(cell_w, height), |ui: &mut egui::Ui| {
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(cell_w, height), Sense::click());
                    let target_t = if selected {
                        1.0
                    } else if resp.hovered() {
                        0.55
                    } else {
                        0.0
                    };
                    let t = ui.ctx().animate_value_with_time(
                        Id::unique(("seg_tint", id_salt, idx)),
                        target_t,
                        0.09,
                    );
                    let bg = lerp_color(CTRL_IDLE_BG, SEL_BG, t);
                    let border = lerp_color(CARD_BORDER, SEL_BORDER, t);
                    let painter = ui.painter();
                    painter.rect_filled(rect, CornerRadius::same(6), bg);
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(6),
                        Stroke::new(1.0, border),
                        egui::StrokeKind::Inside,
                    );

                    if selected {
                        let bar = Rect::from_min_max(
                            Pos2::new(rect.left() + 8.0, rect.bottom() - 2.0),
                            Pos2::new(rect.right() - 8.0, rect.bottom()),
                        );
                        painter.rect_filled(bar, CornerRadius::same(1), ACCENT_RED);
                    }

                    let text_col = if selected {
                        TEXT_PRIMARY
                    } else if resp.hovered() {
                        lerp_color(TEXT_MUTED, TEXT_PRIMARY, 0.7)
                    } else {
                        TEXT_MUTED
                    };
                    painter.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::new(12.5, FontFamily::Proportional),
                        text_col,
                    );
                    resp
                });
                if resp.clicked() && !selected {
                    *current = val;
                    changed = true;
                }
            }
        });
        changed
    }

    /// Flat hairline button conforming to 60-30-10 dark slate styling.
    pub fn subtle_button(ui: &mut egui::Ui, id_salt: &str, label: &str, size: egui::Vec2) -> bool {
        let resp = ui.add_sized(size, |ui: &mut egui::Ui| {
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let hover_t = ui.ctx().animate_bool_with_time(
                Id::unique(("sub_btn", id_salt)),
                resp.hovered(),
                0.09,
            );
            let bg = lerp_color(CTRL_IDLE_BG, SEL_BG, hover_t);
            let border = lerp_color(CARD_BORDER, SEL_BORDER, hover_t);
            let text_col = lerp_color(TEXT_MUTED, TEXT_PRIMARY, hover_t.max(0.55));
            let p = ui.painter();
            p.rect_filled(rect, CornerRadius::same(6), bg);
            p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, border), egui::StrokeKind::Inside);
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::new(12.5, FontFamily::Proportional),
                text_col,
            );
            resp
        });
        resp.clicked()
    }

    /// Primary `#FF4655` CTA button with smooth 90 ms hover transition.
    pub fn primary_cta_button(ui: &mut egui::Ui, id_salt: &str, label: &str, size: egui::Vec2) -> bool {
        let resp = ui.add_sized(size, |ui: &mut egui::Ui| {
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let hover_t = ui.ctx().animate_bool_with_time(
                Id::unique(("cta_btn", id_salt)),
                resp.hovered(),
                0.09,
            );
            let bg = lerp_color(ACCENT_RED, ACCENT_RED_HOVER, hover_t);
            let p = ui.painter();
            p.rect_filled(rect, CornerRadius::same(8), bg);
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::new(15.0, FontFamily::Proportional),
                Color32::WHITE,
            );
            resp
        });
        resp.clicked()
    }

    /// Full-viewport dimmed arena backdrop overlay.
    pub fn draw_backdrop(ctx: &egui::Context, scrim: Color32) {
        let rect = ctx.content_rect();
        ctx.layer_painter(LayerId::new(Order::Background, Id::unique("ui_backdrop")))
            .rect_filled(rect, 0.0, scrim);
    }

    const RIFLE_RECTS: &[[f32; 4]] = &[
        [0.03, 0.35, 0.22, 0.19], // Tactical stock
        [0.24, 0.30, 0.33, 0.19], // Marksman receiver
        [0.27, 0.24, 0.32, 0.06], // Full Picatinny top rail
        [0.36, 0.17, 0.08, 0.07], // Micro reflex optic
        [0.57, 0.32, 0.21, 0.13], // Extended slim handguard
        [0.74, 0.21, 0.03, 0.11], // Front sight post
        [0.78, 0.36, 0.16, 0.05], // Long barrel
        [0.93, 0.34, 0.05, 0.09], // 3-prong flash hider
        [0.45, 0.49, 0.07, 0.29], // Straight 12-round DMR magazine
    ];
    const RIFLE_LINES: &[[f32; 4]] = &[
        [0.31, 0.49, 0.27, 0.78], // Pistol grip
    ];

    const AWP_RECTS: &[[f32; 4]] = &[
        [0.02, 0.38, 0.24, 0.22], // Stock + cheek rest
        [0.24, 0.34, 0.34, 0.20], // Long receiver
        [0.31, 0.12, 0.26, 0.14], // Elevated telescopic scope tube
        [0.54, 0.10, 0.08, 0.18], // Scope objective bell
        [0.36, 0.25, 0.04, 0.10], // Rear scope ring
        [0.50, 0.25, 0.04, 0.10], // Front scope ring
        [0.58, 0.39, 0.33, 0.08], // Heavy sniper barrel
        [0.90, 0.35, 0.08, 0.15], // Rectangular muzzle brake
        [0.43, 0.53, 0.12, 0.22], // Box magazine
        [0.62, 0.47, 0.05, 0.15], // Bipod notch
    ];
    const AWP_LINES: &[[f32; 4]] = &[
        [0.29, 0.52, 0.25, 0.80], // Grip
    ];

    const SCOUT_RECTS: &[[f32; 4]] = &[
        [0.04, 0.35, 0.04, 0.22], // Buttplate
        [0.08, 0.35, 0.18, 0.06], // Skeletonized top rail
        [0.26, 0.33, 0.32, 0.16], // Light slim receiver
        [0.35, 0.18, 0.20, 0.09], // Compact 2.5x optic tube
        [0.40, 0.26, 0.03, 0.08], // Rear ring
        [0.50, 0.26, 0.03, 0.08], // Front ring
        [0.58, 0.37, 0.37, 0.05], // Thin long fluted barrel
        [0.42, 0.49, 0.09, 0.13], // Flush 5-rd magazine
    ];
    const SCOUT_LINES: &[[f32; 4]] = &[
        [0.08, 0.55, 0.26, 0.43], // Skeletonized lower strut
        [0.31, 0.48, 0.26, 0.77], // Agile grip
    ];

    const KARAMBIT_LINES: &[[f32; 4]] = &[
        [0.22, 0.58, 0.42, 0.42], // Ergonomic grip spine
        [0.25, 0.68, 0.46, 0.52], // Grip inner swell
        [0.42, 0.42, 0.65, 0.34], // Blade heel
        [0.46, 0.52, 0.67, 0.46], // Blade inner belly
        [0.65, 0.34, 0.84, 0.48], // Swept talon spine
        [0.67, 0.46, 0.84, 0.58], // Inner silver edge curve
        [0.84, 0.48, 0.90, 0.76], // Talon needle tip outer
        [0.84, 0.58, 0.90, 0.76], // Talon needle tip inner
    ];

    /// Renders a crisp pure-vector weapon silhouette inside `rect` with zero heap allocations.
    pub fn draw_weapon_silhouette(
        painter: &egui::Painter,
        rect: Rect,
        weapon: WeaponId,
        color: Color32,
    ) {
        let w = rect.width();
        let h = rect.height();
        let stroke_w = (h * 0.14).clamp(1.6, 5.0);
        if weapon == WeaponId::Karambit {
            let ring_c = Pos2::new(rect.left() + 0.16 * w, rect.top() + 0.68 * h);
            let ring_r = (h * 0.19).clamp(2.2, 8.5);
            painter.circle_stroke(ring_c, ring_r, Stroke::new((stroke_w * 0.78).max(1.4), color));
            for &[x0, y0, x1, y1] in KARAMBIT_LINES {
                painter.line_segment(
                    [
                        Pos2::new(rect.left() + x0 * w, rect.top() + y0 * h),
                        Pos2::new(rect.left() + x1 * w, rect.top() + y1 * h),
                    ],
                    Stroke::new((stroke_w * 1.15).clamp(1.8, 5.5), color),
                );
            }
            return;
        }
        let (rects, lines) = match weapon {
            WeaponId::Rifle => (RIFLE_RECTS, RIFLE_LINES),
            WeaponId::Awp => (AWP_RECTS, AWP_LINES),
            WeaponId::Scout => (SCOUT_RECTS, SCOUT_LINES),
            WeaponId::Karambit => (&[][..], &[][..]),
        };
        for &[nx, ny, nw, nh] in rects {
            let sub = Rect::from_min_size(
                Pos2::new(rect.left() + nx * w, rect.top() + ny * h),
                egui::vec2((nw * w).max(1.2), (nh * h).max(1.2)),
            );
            painter.rect_filled(sub, CornerRadius::same(1), color);
        }
        for &[x0, y0, x1, y1] in lines {
            painter.line_segment(
                [
                    Pos2::new(rect.left() + x0 * w, rect.top() + y0 * h),
                    Pos2::new(rect.left() + x1 * w, rect.top() + y1 * h),
                ],
                Stroke::new(stroke_w, color),
            );
        }
    }

    /// Renders a compact vector headshot crosshair/diamond badge (`#FF4655` on HS).
    pub fn draw_headshot_icon(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
        painter.circle_stroke(center, radius, Stroke::new(1.3, color));
        painter.circle_filled(center, (radius * 0.36).max(1.2), color);
        for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            painter.line_segment(
                [
                    Pos2::new(center.x + dx * radius * 0.65, center.y + dy * radius * 0.65),
                    Pos2::new(center.x + dx * radius * 1.35, center.y + dy * radius * 1.35),
                ],
                Stroke::new(1.2, color),
            );
        }
    }
}

/// Explicit application screen state machine routing input, cursor lock, simulation, and UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScreen {
    MainMenu,
    Playlists,
    ActiveDrill,
    Paused,
    PostRunReport,
    Replay,
    Settings,
    Career,
}

impl AppScreen {
    #[must_use]
    pub const fn should_lock_cursor(self) -> bool {
        matches!(self, Self::ActiveDrill)
    }

    #[must_use]
    pub const fn should_tick_sim(self) -> bool {
        matches!(self, Self::ActiveDrill)
    }

    #[must_use]
    pub const fn on_escape(self) -> Self {
        match self {
            Self::ActiveDrill => Self::Paused,
            Self::Paused => Self::ActiveDrill,
            Self::Replay => Self::PostRunReport,
            Self::Playlists | Self::Career | Self::PostRunReport => Self::MainMenu,
            Self::MainMenu | Self::Settings => self,
        }
    }
}

/// 4 clean tabs inside the isolated Settings screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    ControlsSens,
    Crosshair,
    VideoVisuals,
    Audio,
}

/// Persistent gameplay/HUD preferences edited exclusively inside `AppScreen::Settings`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameplayPreferences {
    pub operator_auto_rescope: bool,
    pub operator_hold_to_scope: bool,
    pub infinite_ammo_drills: bool,
    pub crosshair_preview_error: bool,
    pub crosshair_preview_move_deg: f32,
    pub hud_scale_mult: f32,
}

impl Default for GameplayPreferences {
    fn default() -> Self {
        Self {
            operator_auto_rescope: true,
            operator_hold_to_scope: false,
            infinite_ammo_drills: true,
            crosshair_preview_error: false,
            crosshair_preview_move_deg: 2.0,
            hud_scale_mult: 1.15,
        }
    }
}

/// Applies the strict 60-30-10 dark tactical egui styling once at startup.
pub fn apply_tactical_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = theme::CARD_BG;
    visuals.panel_fill = theme::NAV_BG;
    visuals.extreme_bg_color = theme::CTRL_IDLE_BG;
    visuals.window_stroke = Stroke::new(1.0, theme::CARD_BORDER);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.widgets.noninteractive.bg_fill = theme::CARD_BG;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, theme::CARD_BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, theme::TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = theme::CTRL_IDLE_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme::CARD_BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, theme::TEXT_MUTED);
    visuals.widgets.hovered.bg_fill = theme::SEL_BG;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme::SEL_BORDER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, theme::TEXT_PRIMARY);
    visuals.widgets.active.bg_fill = Color32::from_rgb(35, 44, 62);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, theme::SEL_BORDER);
    visuals.selection.bg_fill = theme::SEL_BG;
    visuals.selection.stroke = Stroke::new(1.0, theme::SEL_BORDER);
    style.visuals = visuals;
    ctx.set_style_of(egui::Theme::Dark, style);
    ctx.set_theme(egui::Theme::Dark);
}

/// Fixed-capacity ring slot count for zero-allocation floating HUD score popups.
pub const SCORE_POPUP_CAP: usize = 8;

/// Zero-allocation floating score delta popup rendered directly beneath the top HUD pill.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScorePopup {
    pub active: bool,
    pub delta: i32,
    pub kind: ScoreEventKind,
    pub ttl_sec: f32,
}

/// Pre-allocated fixed-capacity kill feed slot for top-right combat notifications.
#[derive(Debug, Clone, Copy)]
pub struct KillFeedItem {
    pub weapon: WeaponId,
    pub headshot: bool,
    pub bot_index: u16,
    pub ttl_sec: f32,
}

#[derive(Debug, Clone)]
pub struct HudFeedbackState {
    pub hitmarker_timer_sec: f32,
    pub hitmarker_duration_sec: f32,
    pub hitmarker_headshot: bool,
    pub kill_banner_timer_sec: f32,
    pub kill_banner_duration_sec: f32,
    pub multi_kill_count: u32,
    pub kill_feed: [Option<KillFeedItem>; 5],
    pub score_popups: [ScorePopup; SCORE_POPUP_CAP],
    pub score_popup_cursor: usize,
    pub last_hit_uv: Option<[f32; 2]>,
    pub last_total_spread_deg: f32,
    pub last_base_spread_deg: f32,
}

impl Default for HudFeedbackState {
    fn default() -> Self {
        Self {
            hitmarker_timer_sec: 0.0,
            hitmarker_duration_sec: 0.14,
            hitmarker_headshot: false,
            kill_banner_timer_sec: 0.0,
            kill_banner_duration_sec: 1.65,
            multi_kill_count: 0,
            kill_feed: [None; 5],
            score_popups: [ScorePopup::default(); SCORE_POPUP_CAP],
            score_popup_cursor: 0,
            last_hit_uv: None,
            last_total_spread_deg: 0.0,
            last_base_spread_deg: 0.0,
        }
    }
}

impl HudFeedbackState {
    pub fn record_hit(&mut self, headshot: bool, uv: [f32; 2]) {
        self.hitmarker_duration_sec = 0.14;
        self.hitmarker_timer_sec = 0.14;
        self.hitmarker_headshot = headshot;
        self.last_hit_uv = Some(uv);
    }

    pub fn record_kill(&mut self, weapon: WeaponId, headshot: bool, bot_index: u16) {
        self.kill_banner_duration_sec = 1.65;
        self.kill_banner_timer_sec = 1.65;
        self.multi_kill_count = self.multi_kill_count.saturating_add(1).min(5);
        for i in (1..self.kill_feed.len()).rev() {
            self.kill_feed[i] = self.kill_feed[i - 1];
        }
        self.kill_feed[0] = Some(KillFeedItem {
            weapon,
            headshot,
            bot_index,
            ttl_sec: 4.5,
        });
    }

    pub fn record_score_event(&mut self, delta: i32, kind: ScoreEventKind) {
        if kind == ScoreEventKind::None || delta == 0 {
            return;
        }
        self.score_popups[self.score_popup_cursor] = ScorePopup {
            active: true,
            delta,
            kind,
            ttl_sec: 0.60,
        };
        self.score_popup_cursor = (self.score_popup_cursor + 1) % SCORE_POPUP_CAP;
    }

    pub fn step_timers(&mut self, dt: f32) {
        self.hitmarker_timer_sec = (self.hitmarker_timer_sec - dt).max(0.0);
        self.kill_banner_timer_sec = (self.kill_banner_timer_sec - dt).max(0.0);
        for slot in &mut self.kill_feed {
            if let Some(item) = slot {
                item.ttl_sec -= dt;
                if item.ttl_sec <= 0.0 {
                    *slot = None;
                }
            }
        }
        for popup in &mut self.score_popups {
            if popup.active {
                popup.ttl_sec -= dt;
                if popup.ttl_sec <= 0.0 {
                    popup.active = false;
                }
            }
        }
    }
}

/// Renders the VALORANT-style Live Shooting Error Graph (Blue = Movement Error, Orange = Firing Error).
#[must_use]
pub fn compute_hud_scale(screen_height_px: f32, user_mult: f32) -> f32 {
    ((screen_height_px / 1080.0).clamp(0.85, 1.50) * user_mult.clamp(0.80, 1.50)).clamp(0.75, 2.0)
}

/// Renders the VALORANT-style stacked Shooting Error telemetry widget cleanly above the weapon card.
pub fn draw_shooting_error_hud(
    ctx: &egui::Context,
    screen_rect: Rect,
    ring: &ShootingErrorRing,
    hud_scale_mult: f32,
) {
    let s = compute_hud_scale(screen_rect.height(), hud_scale_mult);
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("shooting_error")));
    let graph_w = 260.0 * s;
    let graph_h = 88.0 * s;
    let margin = 18.0 * s;
    let card_clear_bottom = 132.0 * s;
    let panel = Rect::from_min_size(
        Pos2::new(
            screen_rect.right() - graph_w - margin,
            screen_rect.bottom() - graph_h - card_clear_bottom,
        ),
        egui::vec2(graph_w, graph_h),
    );

    let cr = (6.0 * s).round().clamp(4.0, 12.0) as u8;
    painter.rect_filled(panel, CornerRadius::same(cr), theme::hud_pill_bg());
    painter.rect_stroke(
        panel,
        CornerRadius::same(cr),
        Stroke::new((1.0 * s).max(1.0), theme::CARD_BORDER),
        egui::StrokeKind::Inside,
    );

    painter.text(
        Pos2::new(panel.left() + 10.0 * s, panel.top() + 6.0 * s),
        Align2::LEFT_TOP,
        "SHOOTING ERROR",
        FontId::proportional(11.5 * s),
        theme::TEXT_MUTED,
    );
    painter.text(
        Pos2::new(panel.right() - 10.0 * s, panel.top() + 6.0 * s),
        Align2::RIGHT_TOP,
        "MOVE / FIRE",
        FontId::proportional(11.0 * s),
        theme::TEXT_META,
    );

    let plot_rect = Rect::from_min_max(
        Pos2::new(panel.left() + 10.0 * s, panel.top() + 24.0 * s),
        Pos2::new(panel.right() - 10.0 * s, panel.bottom() - 8.0 * s),
    );

    let slots = 32usize;
    let bar_pitch = plot_rect.width() / slots as f32;
    let bar_w = (bar_pitch - 1.5 * s).max(2.0 * s);
    let max_err_deg = 6.0_f32;
    let count = ring.len();

    if ring.is_empty() {
        painter.text(
            plot_rect.center(),
            Align2::CENTER_CENTER,
            "No shots yet",
            FontId::proportional(12.0 * s),
            theme::TEXT_META,
        );
        return;
    }

    for i in 0..count {
        let Some(sample) = ring.get_chronological(i) else {
            continue;
        };
        let slot_idx = slots - count + i;
        let x0 = plot_rect.left() + slot_idx as f32 * bar_pitch;
        let x1 = x0 + bar_w;

        let move_h =
            ((sample.movement_error_deg / max_err_deg).clamp(0.0, 1.0) * plot_rect.height()).max(0.0);
        let fire_h = ((sample.firing_error_deg / max_err_deg).clamp(0.0, 1.0)
            * (plot_rect.height() - move_h))
            .max(0.0);

        let base_y = plot_rect.bottom();
        if move_h > 0.5 {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, base_y - move_h), Pos2::new(x1, base_y)),
                0.0,
                Color32::from_rgb(59, 164, 255),
            );
        }
        if fire_h > 0.5 {
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(x0, base_y - move_h - fire_h),
                    Pos2::new(x1, base_y - move_h),
                ),
                0.0,
                Color32::from_rgb(255, 158, 44),
            );
        }
        if move_h <= 0.5 && fire_h <= 0.5 {
            let col = if sample.headshot {
                theme::ACCENT_MINT
            } else if sample.hit && sample.in_deadzone {
                Color32::from_rgb(130, 215, 255)
            } else {
                theme::TEXT_META
            };
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, base_y - 2.0 * s), Pos2::new(x1, base_y)),
                0.0,
                col,
            );
        }
    }
}

/// Snapshot of live combat telemetry drawn by the zero-allocation HUD.
pub struct CombatHudSnapshot<'a> {
    pub speed_mps: f32,
    pub deadzone_mps: f32,
    pub max_run_mps: f32,
    pub in_deadzone: bool,
    pub show_velocity_pill: bool,
    pub hud_scale_mult: f32,
    pub weapon: WeaponId,
    pub primary_weapon: WeaponId,
    pub ammo: u32,
    pub mag_size: u32,
    pub infinite_ammo: bool,
    pub reloading: bool,
    pub reload_progress: Option<f32>,
    pub bolt_ready_fraction: Option<f32>,
    pub armor_rule: ArmorRule,
    pub goal: DrillGoal,
    pub bot_mode: BotMovementMode,
    pub feedback: &'a HudFeedbackState,
    pub metrics: &'a DrillMetrics,
    pub fps: f32,
}

fn format_stopwatch(secs: f32) -> String {
    let clamped = secs.max(0.0);
    let mins = (clamped / 60.0).floor() as u32;
    let rem = clamped - mins as f32 * 60.0;
    format!("{mins:02}:{rem:04.1}")
}

/// Renders the competitive scaled active HUD with crisp telemetry, `[1]`/`[3]` slot pills, and zero-alloc animations.
pub fn draw_combat_hud(
    ctx: &egui::Context,
    screen_rect: Rect,
    snap: &CombatHudSnapshot<'_>,
) {
    let s = compute_hud_scale(screen_rect.height(), snap.hud_scale_mult);
    let feedback = snap.feedback;
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("combat_hud")));

    // 0. Translucent Scaled Top-Center Bar (SCORE | PROGRESS | ACC | HS | STREAK | Mode · FPS)
    let pill_w = (760.0 * s).min((screen_rect.width() - 32.0).max(480.0));
    let bar_h = 50.0 * s;
    let top_bar = Rect::from_center_size(
        Pos2::new(screen_rect.center().x, 12.0 * s + bar_h * 0.5),
        egui::vec2(pill_w, bar_h),
    );
    let bar_cr = (8.0 * s).round().clamp(6.0, 14.0) as u8;
    painter.rect_filled(top_bar, CornerRadius::same(bar_cr), theme::hud_pill_bg());
    painter.rect_stroke(
        top_bar,
        CornerRadius::same(bar_cr),
        Stroke::new((1.0 * s).max(1.0), theme::CARD_BORDER),
        egui::StrokeKind::Inside,
    );

    let score_anim_sec = if snap.metrics.shots_fired == 0 && snap.metrics.score == 0 {
        0.0
    } else {
        0.14
    };
    let anim_score = ctx
        .animate_value_with_time(
            Id::unique("hud_live_score"),
            snap.metrics.score as f32,
            score_anim_sec,
        )
        .round() as i32;

    let progress_str = match snap.goal {
        DrillGoal::BotQuota(q) => {
            format!("{} / {}   {}", snap.metrics.kills, q, format_stopwatch(snap.metrics.elapsed_sec))
        }
        DrillGoal::Timed(_) => {
            let rem = (snap.metrics.duration_sec - snap.metrics.elapsed_sec).max(0.0);
            format_stopwatch(rem)
        }
        DrillGoal::Endless => format!("UNRANKED   {}", format_stopwatch(snap.metrics.elapsed_sec)),
    };

    let progress_col = if matches!(snap.goal, DrillGoal::Endless) {
        theme::ACCENT_AMBER
    } else {
        theme::TEXT_PRIMARY
    };
    let streak_col = if snap.metrics.streak >= 3 {
        theme::ACCENT_AMBER
    } else {
        theme::TEXT_MUTED
    };

    let y_mid = top_bar.center().y;
    let bw = top_bar.width();

    painter.text(
        Pos2::new(top_bar.left() + 0.024 * bw, y_mid),
        Align2::LEFT_CENTER,
        format!("SCORE {}", theme::format_commas_i32(anim_score)),
        FontId::new(20.0 * s, FontFamily::Monospace),
        theme::TEXT_PRIMARY,
    );
    painter.text(
        Pos2::new(top_bar.left() + 0.275 * bw, y_mid),
        Align2::LEFT_CENTER,
        progress_str,
        FontId::new(18.5 * s, FontFamily::Monospace),
        progress_col,
    );
    painter.text(
        Pos2::new(top_bar.left() + 0.515 * bw, y_mid),
        Align2::LEFT_CENTER,
        format!("ACC {:.0}%", snap.metrics.accuracy_pct()),
        FontId::new(14.5 * s, FontFamily::Monospace),
        theme::TEXT_MUTED,
    );
    painter.text(
        Pos2::new(top_bar.left() + 0.630 * bw, y_mid),
        Align2::LEFT_CENTER,
        format!("HS {:.0}%", snap.metrics.headshot_pct()),
        FontId::new(14.5 * s, FontFamily::Monospace),
        theme::TEXT_MUTED,
    );
    painter.text(
        Pos2::new(top_bar.left() + 0.735 * bw, y_mid),
        Align2::LEFT_CENTER,
        format!("x{}", snap.metrics.streak),
        FontId::new(14.5 * s, FontFamily::Monospace),
        streak_col,
    );
    painter.text(
        Pos2::new(top_bar.right() - 0.020 * bw, y_mid),
        Align2::RIGHT_CENTER,
        format!("{} · {:.0}", snap.bot_mode.label(), snap.fps),
        FontId::new(13.0 * s, FontFamily::Monospace),
        theme::TEXT_META,
    );

    // 0b. Floating Score Delta Popups beneath Top Pill
    for (idx, popup) in feedback.score_popups.iter().enumerate() {
        if !popup.active {
            continue;
        }
        let progress = 1.0 - (popup.ttl_sec / 0.60).clamp(0.0, 1.0);
        let ease = theme::ease_out_cubic(progress);
        let alpha_scale = (1.0 - progress * progress).clamp(0.0, 1.0);
        let base_y = top_bar.bottom() + 24.0 * s - 20.0 * s * ease;
        let lateral = ((idx % 3) as f32 - 1.0) * 16.0 * s;
        let (tag, col) = match popup.kind {
            ScoreEventKind::KillHeadshot => ("HS", theme::ACCENT_MINT),
            ScoreEventKind::KillDeadzone => ("DZ", theme::ACCENT_MINT),
            ScoreEventKind::Kill => ("KILL", theme::TEXT_PRIMARY),
            ScoreEventKind::MissDeadzone => ("MISS", theme::ACCENT_RED),
            ScoreEventKind::MissMoving => ("MOVE", theme::ACCENT_RED),
            ScoreEventKind::None => continue,
        };
        let sign = if popup.delta > 0 { "+" } else { "" };
        painter.text(
            Pos2::new(top_bar.left() + 0.11 * bw + lateral, base_y),
            Align2::CENTER_CENTER,
            format!("{sign}{} {tag}", theme::format_commas_i32(popup.delta)),
            FontId::new(14.5 * s, FontFamily::Monospace),
            theme::scale_alpha(col, alpha_scale),
        );
    }

    // 1. Crisp Hitmarker with subtle 80 ms scale-pop + fade
    if feedback.hitmarker_timer_sec > 0.0 {
        let elapsed = (feedback.hitmarker_duration_sec - feedback.hitmarker_timer_sec).max(0.0);
        let pop_t = ((0.08 - elapsed) / 0.08).clamp(0.0, 1.0);
        let scale = (1.0 + 0.28 * pop_t) * s;
        let fade = (feedback.hitmarker_timer_sec / feedback.hitmarker_duration_sec.max(0.01)).clamp(0.0, 1.0);
        let c = screen_rect.center();
        let col = theme::scale_alpha(
            if feedback.hitmarker_headshot {
                theme::ACCENT_RED
            } else {
                theme::TEXT_PRIMARY
            },
            fade,
        );
        let stroke = Stroke::new((if feedback.hitmarker_headshot { 2.4 } else { 1.6 }) * s, col);
        let inner = 5.5 * scale;
        let outer = (if feedback.hitmarker_headshot { 14.5 } else { 11.0 }) * scale;
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            painter.line_segment(
                [
                    Pos2::new(c.x + sx * inner, c.y + sy * inner),
                    Pos2::new(c.x + sx * outer, c.y + sy * outer),
                ],
                stroke,
            );
        }
        if feedback.hitmarker_headshot {
            painter.circle_stroke(
                c,
                15.0 * scale,
                Stroke::new(1.2 * s, theme::scale_alpha(theme::ACCENT_AMBER, fade)),
            );
        }
    }

    // 2. Toggleable Live Velocity / Deadzone Indicator (bottom-center)
    if snap.show_velocity_pill {
        let gauge_w = 276.0 * s;
        let gauge_h = 9.0 * s;
        let gx = screen_rect.center().x - gauge_w * 0.5;
        let gy = screen_rect.bottom() - 32.0 * s;
        let g_cr = (4.0 * s).round().clamp(2.0, 8.0) as u8;
        let gauge_rect = Rect::from_min_size(Pos2::new(gx, gy), egui::vec2(gauge_w, gauge_h));
        painter.rect_filled(gauge_rect, CornerRadius::same(g_cr), theme::hud_pill_bg());

        let fill_frac = (snap.speed_mps / snap.max_run_mps.max(0.1)).clamp(0.0, 1.0);
        let fill_col = if snap.in_deadzone {
            theme::ACCENT_MINT
        } else {
            theme::ACCENT_RED
        };
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(gx, gy),
                egui::vec2(gauge_w * fill_frac, gauge_h),
            ),
            CornerRadius::same(g_cr),
            fill_col,
        );
        let dz_x = gx + gauge_w * (snap.deadzone_mps / snap.max_run_mps.max(0.1)).clamp(0.0, 1.0);
        painter.line_segment(
            [Pos2::new(dz_x, gy - 3.0 * s), Pos2::new(dz_x, gy + gauge_h + 3.0 * s)],
            Stroke::new((1.8 * s).max(1.2), theme::TEXT_PRIMARY),
        );
        painter.text(
            Pos2::new(screen_rect.center().x, gy - 6.0 * s),
            Align2::CENTER_BOTTOM,
            if snap.in_deadzone {
                "DEADZONE"
            } else {
                "MOVING"
            },
            FontId::new(13.5 * s, FontFamily::Monospace),
            fill_col,
        );
    }

    // 3. Scaled Weapon Silhouette Card & Tactical `[1]` / `[3]` Slot Pills (bottom-right)
    let margin = 18.0 * s;
    let card_w = 260.0 * s;
    let card_h = 102.0 * s;
    let w_panel = Rect::from_min_size(
        Pos2::new(screen_rect.right() - card_w - margin, screen_rect.bottom() - card_h - margin),
        egui::vec2(card_w, card_h),
    );
    painter.rect_filled(w_panel, CornerRadius::same(bar_cr), theme::hud_pill_bg());
    painter.rect_stroke(
        w_panel,
        CornerRadius::same(bar_cr),
        Stroke::new((1.0 * s).max(1.0), theme::CARD_BORDER),
        egui::StrokeKind::Inside,
    );

    // Tactical slot pills along top of weapon card
    let pill_h = 22.0 * s;
    let gap = 6.0 * s;
    let slot_w = (card_w - 20.0 * s - gap) * 0.5;
    let slots = [
        (1_u8, snap.primary_weapon.name(), snap.weapon != WeaponId::Karambit),
        (3_u8, "Karambit", snap.weapon == WeaponId::Karambit),
    ];
    for (idx, (num, slot_label, active_slot)) in slots.into_iter().enumerate() {
        let sx = w_panel.left() + 10.0 * s + idx as f32 * (slot_w + gap);
        let sy = w_panel.top() + 8.0 * s;
        let srect = Rect::from_min_size(Pos2::new(sx, sy), egui::vec2(slot_w, pill_h));
        let p_cr = (4.0 * s).round().clamp(3.0, 8.0) as u8;
        painter.rect_filled(
            srect,
            CornerRadius::same(p_cr),
            if active_slot {
                theme::SEL_BG
            } else {
                theme::CTRL_IDLE_BG
            },
        );
        if active_slot {
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(srect.left() + 4.0 * s, srect.bottom() - 2.2 * s),
                    egui::vec2(srect.width() - 8.0 * s, 2.2 * s),
                ),
                CornerRadius::same(1),
                theme::ACCENT_RED,
            );
        }
        painter.text(
            srect.center(),
            Align2::CENTER_CENTER,
            format!("[{num}] {slot_label}"),
            FontId::new(11.5 * s, FontFamily::Monospace),
            if active_slot {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
        );
    }

    let icon_rect = Rect::from_min_size(
        Pos2::new(w_panel.left() + 12.0 * s, w_panel.top() + 36.0 * s),
        egui::vec2(128.0 * s, 38.0 * s),
    );
    theme::draw_weapon_silhouette(&painter, icon_rect, snap.weapon, theme::TEXT_PRIMARY);
    painter.text(
        Pos2::new(w_panel.left() + 12.0 * s, w_panel.bottom() - 11.0 * s),
        Align2::LEFT_BOTTOM,
        format!("{} · {}", snap.weapon.name(), snap.armor_rule.label()),
        FontId::new(11.5 * s, FontFamily::Proportional),
        theme::TEXT_MUTED,
    );
    let (ammo_label, ammo_col) = if snap.weapon == WeaponId::Karambit {
        ("MELEE".to_owned(), Color32::from_rgb(192, 132, 252))
    } else if snap.reloading {
        ("RELOAD".to_owned(), theme::ACCENT_AMBER)
    } else if snap.infinite_ammo {
        (format!("{} / INF", snap.ammo), theme::ACCENT_MINT)
    } else {
        (format!("{} / {}", snap.ammo, snap.mag_size), theme::ACCENT_MINT)
    };
    painter.text(
        Pos2::new(w_panel.right() - 12.0 * s, w_panel.top() + 56.0 * s),
        Align2::RIGHT_CENTER,
        ammo_label,
        FontId::new(26.0 * s, FontFamily::Monospace),
        ammo_col,
    );

    if let Some(frac) = snap.reload_progress.or(snap.bolt_ready_fraction) {
        let bar_rect = Rect::from_min_size(
            Pos2::new(w_panel.left() + 10.0 * s, w_panel.bottom() - 7.0 * s),
            egui::vec2(w_panel.width() - 20.0 * s, 3.5 * s),
        );
        painter.rect_filled(bar_rect, CornerRadius::same(2), theme::CTRL_IDLE_BG);
        let ready = snap.reload_progress.is_none() && frac >= 0.999;
        let fill_col = if ready {
            theme::ACCENT_MINT
        } else {
            theme::ACCENT_AMBER
        };
        painter.rect_filled(
            Rect::from_min_size(
                bar_rect.min,
                egui::vec2(bar_rect.width() * frac.clamp(0.0, 1.0), 3.5 * s),
            ),
            CornerRadius::same(2),
            fill_col,
        );
    }

    // 4. Scaled Kill-Banner Emblem (~56 px diameter at 1080p)
    if feedback.kill_banner_timer_sec > 0.0 {
        let elapsed = (feedback.kill_banner_duration_sec - feedback.kill_banner_timer_sec).max(0.0);
        let pop_t = ((0.08 - elapsed) / 0.08).clamp(0.0, 1.0);
        let scale = (1.0 + 0.25 * pop_t) * s;
        let cy = screen_rect.bottom() - 118.0 * s;
        let cx = screen_rect.center().x;
        let fade = (feedback.kill_banner_timer_sec / 0.35).clamp(0.0, 1.0);
        let emblem_col = theme::scale_alpha(theme::ACCENT_RED, fade);
        let r = 22.0 * scale;
        painter.circle_filled(
            Pos2::new(cx, cy),
            r,
            theme::scale_alpha(theme::CARD_BG, fade * 0.92),
        );
        painter.circle_stroke(Pos2::new(cx, cy), r, Stroke::new(2.2 * s, emblem_col));
        let pips = feedback.multi_kill_count.max(1);
        for p in 0..pips {
            let offset = (p as f32 - (pips as f32 - 1.0) * 0.5) * 10.0 * s;
            painter.circle_filled(Pos2::new(cx + offset, cy + r + 8.0 * s), 3.5 * s, emblem_col);
        }
    }

    // 5. Scaled Top-Right Kill Feed
    for (idx, slot) in feedback.kill_feed.iter().enumerate() {
        let Some(item) = slot else {
            continue;
        };
        let fade = (item.ttl_sec / 0.45).clamp(0.0, 1.0);
        let y = margin + idx as f32 * (30.0 * s);
        let feed_w = 196.0 * s;
        let feed_h = 25.0 * s;
        let rect = Rect::from_min_size(
            Pos2::new(screen_rect.right() - feed_w - margin, y),
            egui::vec2(feed_w, feed_h),
        );
        let f_cr = (4.0 * s).round().clamp(3.0, 8.0) as u8;
        painter.rect_filled(
            rect,
            CornerRadius::same(f_cr),
            theme::scale_alpha(theme::hud_pill_bg(), fade),
        );
        let w_icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 8.0 * s, rect.center().y - 7.5 * s),
            egui::vec2(46.0 * s, 15.0 * s),
        );
        theme::draw_weapon_silhouette(
            &painter,
            w_icon_rect,
            item.weapon,
            theme::scale_alpha(theme::TEXT_PRIMARY, fade),
        );
        let col = theme::scale_alpha(
            if item.headshot {
                theme::ACCENT_RED
            } else {
                theme::TEXT_MUTED
            },
            fade,
        );
        if item.headshot {
            theme::draw_headshot_icon(
                &painter,
                Pos2::new(rect.left() + 72.0 * s, rect.center().y),
                6.0 * s,
                col,
            );
        } else {
            painter.circle_filled(Pos2::new(rect.left() + 72.0 * s, rect.center().y), 3.5 * s, col);
        }
        painter.text(
            Pos2::new(rect.right() - 10.0 * s, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("#{}", item.bot_index),
            FontId::new(14.0 * s, FontFamily::Monospace),
            col,
        );
    }
}

/// Top navigation destinations shared across the full-viewport lobby shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopNavTab {
    Play,
    Playlists,
    Career,
    Settings,
}

impl TopNavTab {
    const ALL: [(Self, &str); 4] = [
        (Self::Play, "PLAY"),
        (Self::Playlists, "PLAYLISTS"),
        (Self::Career, "CAREER"),
        (Self::Settings, "SETTINGS"),
    ];

    const fn to_screen(self) -> AppScreen {
        match self {
            Self::Play => AppScreen::MainMenu,
            Self::Playlists => AppScreen::Playlists,
            Self::Career => AppScreen::Career,
            Self::Settings => AppScreen::Settings,
        }
    }
}

fn draw_top_nav_panel(
    ui: &mut egui::Ui,
    active_tab: TopNavTab,
    profile: &PlayerProfile,
    has_last_report: bool,
    actions: &mut MenuFlowActions,
) {
    let text_visible = Color32::from_rgb(241, 245, 249);
    let nav_frame = egui::Frame::new()
        .fill(Color32::from_rgb(14, 18, 26))
        .inner_margin(egui::Margin::symmetric(20, 10));

    egui::Panel::top("valtrain_top_nav")
        .exact_size(52.0)
        .frame(nav_frame)
        .show(ui, |ui| {
            let inner_rect = ui.max_rect();
            let bar_h = inner_rect.height().max(24.0);
            let tab_w = if inner_rect.width() < 900.0 { 82.0 } else { 100.0 };
            let tabs_gap = 4.0_f32;
            let total_tabs_w = tab_w * 4.0 + tabs_gap * 3.0;
            let right_w = if has_last_report { 314.0 } else { 218.0 };
            let word_w = 120.0_f32;

            let ideal_tabs_left = inner_rect.center().x - total_tabs_w * 0.5;
            let min_tabs_left = inner_rect.left() + word_w + 8.0;
            let max_tabs_left = (inner_rect.right() - right_w - total_tabs_w - 8.0).max(min_tabs_left);
            let tabs_left = ideal_tabs_left.clamp(min_tabs_left, max_tabs_left);
            let left_spacer = (tabs_left - (inner_rect.left() + word_w)).max(8.0);

            let mut active_center_x = tabs_left + tab_w * 0.5;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // Left wordmark
                ui.allocate_ui_with_layout(
                    egui::vec2(word_w, bar_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(
                            egui::RichText::new("VALTRAIN")
                                .size(16.0)
                                .strong()
                                .color(text_visible),
                        );
                    },
                );

                ui.add_space(left_spacer);

                // Center 4 equal-width tabs (zero wrap) + smooth 140 ms sliding underline
                ui.allocate_ui_with_layout(
                    egui::vec2(total_tabs_w, bar_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = tabs_gap;
                        for (idx, &(tab, label)) in TopNavTab::ALL.iter().enumerate() {
                            let is_active = tab == active_tab;
                            let resp = ui.add_sized(egui::vec2(tab_w, bar_h), |ui: &mut egui::Ui| {
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(tab_w, bar_h),
                                    egui::Sense::click(),
                                );
                                let hover_t = ui.ctx().animate_bool_with_time(
                                    Id::unique(("nav_tab_hover", idx)),
                                    resp.hovered() || is_active,
                                    0.09,
                                );
                                let text_col = if is_active {
                                    text_visible
                                } else {
                                    theme::lerp_color(theme::TEXT_MUTED, text_visible, hover_t * 0.85)
                                };
                                ui.painter().text(
                                    rect.center(),
                                    Align2::CENTER_CENTER,
                                    label,
                                    FontId::new(12.5, FontFamily::Proportional),
                                    text_col,
                                );
                                resp
                            });
                            if is_active {
                                active_center_x = resp.rect.center().x;
                            }
                            if resp.clicked() && !is_active {
                                actions.nav_screen = Some(tab.to_screen());
                            }
                        }
                    },
                );

                // Right side: clickable Rank Pill + subtle Last Report link + minimal Quit
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;

                    let quit_resp = ui.add_sized(egui::vec2(56.0, 28.0), |ui: &mut egui::Ui| {
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(56.0, 28.0),
                            egui::Sense::click(),
                        );
                        let quit_t = ui.ctx().animate_bool_with_time(
                            Id::unique("nav_quit_h"),
                            resp.hovered(),
                            0.09,
                        );
                        let p = ui.painter();
                        p.rect_filled(
                            rect,
                            CornerRadius::same(6),
                            theme::lerp_color(theme::CARD_BG, theme::SEL_BG, quit_t),
                        );
                        p.rect_stroke(
                            rect,
                            CornerRadius::same(6),
                            Stroke::new(
                                1.0,
                                theme::lerp_color(theme::CARD_BORDER, theme::SEL_BORDER, quit_t),
                            ),
                            egui::StrokeKind::Inside,
                        );
                        p.text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            "Quit",
                            FontId::new(12.0, FontFamily::Proportional),
                            text_visible,
                        );
                        resp
                    });
                    if quit_resp.clicked() {
                        actions.quit_app = true;
                    }

                    let rank_text = format!("{} · {} RR", profile.rank_name(), profile.rr);
                    let rr_frac = (f32::from(profile.rr) / 100.0).clamp(0.0, 1.0);
                    let pill_resp = ui.add_sized(egui::vec2(152.0, 30.0), |ui: &mut egui::Ui| {
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(152.0, 30.0),
                            egui::Sense::click(),
                        );
                        let pill_t = ui.ctx().animate_bool_with_time(
                            Id::unique("nav_pill_h"),
                            resp.hovered(),
                            0.09,
                        );
                        let p = ui.painter();
                        p.rect_filled(
                            rect,
                            CornerRadius::same(6),
                            theme::lerp_color(theme::CARD_BG, theme::SEL_BG, pill_t),
                        );
                        p.rect_stroke(
                            rect,
                            CornerRadius::same(6),
                            Stroke::new(
                                1.0,
                                theme::lerp_color(theme::CARD_BORDER, theme::SEL_BORDER, pill_t),
                            ),
                            egui::StrokeKind::Inside,
                        );
                        p.text(
                            Pos2::new(rect.center().x, rect.center().y - 1.5),
                            Align2::CENTER_CENTER,
                            &rank_text,
                            FontId::new(11.5, FontFamily::Monospace),
                            text_visible,
                        );
                        let bar_track = Rect::from_min_max(
                            Pos2::new(rect.left() + 8.0, rect.bottom() - 3.0),
                            Pos2::new(rect.right() - 8.0, rect.bottom()),
                        );
                        p.rect_filled(bar_track, CornerRadius::same(1), theme::NAV_BORDER);
                        p.rect_filled(
                            Rect::from_min_size(bar_track.min, egui::vec2(bar_track.width() * rr_frac, 3.0)),
                            CornerRadius::same(1),
                            theme::ACCENT_RED,
                        );
                        resp
                    });
                    if pill_resp.clicked() && active_tab != TopNavTab::Career {
                        actions.nav_screen = Some(AppScreen::Career);
                    }

                    if has_last_report {
                        let rep_resp = ui.add_sized(egui::vec2(86.0, 28.0), |ui: &mut egui::Ui| {
                            let (rect, resp) = ui.allocate_exact_size(
                                egui::vec2(86.0, 28.0),
                                egui::Sense::click(),
                            );
                            let rep_t = ui.ctx().animate_bool_with_time(
                                Id::unique("nav_rep_h"),
                                resp.hovered(),
                                0.09,
                            );
                            let p = ui.painter();
                            p.rect_filled(
                                rect,
                                CornerRadius::same(6),
                                theme::lerp_color(theme::CARD_BG, theme::SEL_BG, rep_t),
                            );
                            p.rect_stroke(
                                rect,
                                CornerRadius::same(6),
                                Stroke::new(1.0, theme::CARD_BORDER),
                                egui::StrokeKind::Inside,
                            );
                            p.text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                "Last Report",
                                FontId::new(11.5, FontFamily::Proportional),
                                text_visible,
                            );
                            resp
                        });
                        if rep_resp.clicked() {
                            actions.open_last_report = true;
                        }
                    }
                });
            });

            // Smooth 140 ms horizontally sliding 2px #FF4655 underline under active tab
            let anim_x = ui.ctx().animate_value_with_time(
                Id::unique("top_nav_underline_x"),
                active_center_x,
                0.14,
            );
            let underline_w = 56.0_f32;
            ui.painter().rect_filled(
                Rect::from_min_max(
                    Pos2::new(anim_x - underline_w * 0.5, inner_rect.bottom() - 2.0),
                    Pos2::new(anim_x + underline_w * 0.5, inner_rect.bottom()),
                ),
                CornerRadius::same(1),
                theme::ACCENT_RED,
            );
        });
}

/// Renders the shared 52px top navigation bar with smooth 140 ms sliding underline, rank pill, and Quit button.
pub fn draw_top_nav_bar(
    ctx: &egui::Context,
    active_tab: TopNavTab,
    profile: &PlayerProfile,
    has_last_report: bool,
    actions: &mut MenuFlowActions,
) {
    let screen_rect = ctx.content_rect();
    let nav_rect = Rect::from_min_size(screen_rect.min, egui::vec2(screen_rect.width(), 52.0));
    egui::Area::new(Id::unique("valtrain_top_nav_host"))
        .order(Order::Middle)
        .fixed_pos(nav_rect.min)
        .default_size(nav_rect.size())
        .constrain(false)
        .movable(false)
        .show(ctx, |ui| {
            let mut nav_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(nav_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            nav_ui.shrink_clip_rect(nav_rect);
            draw_top_nav_panel(&mut nav_ui, active_tab, profile, has_last_report, actions);
            ui.expand_to_include_rect(nav_rect);
        });
}

/// User-preference state bound into the dedicated 4-tab Settings view.
pub struct SettingsMenuMut<'a> {
    pub active_tab: &'a mut SettingsTab,
    pub profile: &'a PlayerProfile,
    pub has_last_report: bool,
    pub opened_from_pause: bool,
    pub screen_enter_t: f32,
    pub prefs: &'a mut GameplayPreferences,
    pub dpi_converter: &'a mut CrossDeviceDpiConfig,
    pub sens_mapper: &'a mut SensitivityMapper,
    pub crosshair: &'a mut ValorantCrosshair,
    pub crosshair_code_input: &'a mut String,
    pub crosshair_toast: &'a mut Option<(String, bool)>,
    pub preview_weapon: WeaponId,
    pub graphics: &'a mut GraphicsSettings,
    pub fps_cap: &'a mut FpsCap,
    pub audio_volume: &'a mut f32,
    pub audio_muted: &'a mut bool,
    pub audio_device_label: &'a str,
    pub audio_overrides_loaded: usize,
    pub supports_msaa_2x: bool,
    pub supports_msaa_4x: bool,
    pub graphics_changed: bool,
    pub audio_changed: bool,
    pub test_audio_clip: Option<SoundClipId>,
    pub back_requested: bool,
    pub nav_screen: Option<AppScreen>,
    pub open_last_report: bool,
    pub quit_app: bool,
}

/// Actions returned from lobby, playlists, or pause screens.
#[derive(Debug, Clone, Copy, Default)]
pub struct MenuFlowActions {
    pub start_drill: bool,
    pub start_playlist: Option<WarmupPlaylistPreset>,
    pub start_calibration: bool,
    pub start_promotion_trial: bool,
    pub open_settings: bool,
    pub open_last_report: bool,
    pub nav_screen: Option<AppScreen>,
    pub resume: bool,
    pub restart: bool,
    pub finish_and_report: bool,
    pub exit_to_main_menu: bool,
    pub quit_app: bool,
}

/// Mutable state bindings for the minimalist 2-pane `PLAY` workspace (`AppScreen::MainMenu`).
pub struct MainMenuMut<'a> {
    pub profile: &'a PlayerProfile,
    pub drill_kind: &'a mut DrillKind,
    pub drill_goal: &'a mut DrillGoal,
    pub bot_mode: &'a mut BotMovementMode,
    pub rank_tier: &'a mut RankTierBand,
    pub active_weapon: &'a mut WeaponId,
    pub armor_rule: &'a mut ArmorRule,
    pub peeker_latency_ms: &'a mut u32,
    pub allow_free_move_hold: &'a mut bool,
    pub advanced_options_open: &'a mut bool,
    pub drill_pbs: [Option<i32>; 6],
    pub selected_mode_pb: Option<&'a ModePersonalBest>,
    pub has_last_report: bool,
    pub screen_enter_t: f32,
    pub weapon_switched: bool,
    pub drill_changed: bool,
    pub config_changed: bool,
}

const fn mode_card_copy(kind: DrillKind) -> (&'static str, &'static str) {
    match kind {
        DrillKind::AngleHold(_) => ("Angle Hold", "Defend cover against humanized peeks"),
        DrillKind::AngleClear => ("Angle Clear", "Slice corners and clear off-angles"),
        DrillKind::DeadzoneStrafe => ("Deadzone Strafe", "Counter-strafe & zero-error tapping"),
        DrillKind::MicroAdjust => ("Micro-Adjust", "Tight horizontal head-level flicks"),
        DrillKind::Gridshot(_) => ("Gridshot", "High-tempo 3-target speed & precision"),
        DrillKind::FreeRange => ("Free Range", "Unranked warmup sandbox"),
    }
}

/// Renders the calm minimalist 2-pane `PLAY` workspace under the 52px top navigation bar.
pub fn draw_main_menu(ctx: &egui::Context, state: &mut MainMenuMut<'_>) -> MenuFlowActions {
    let mut actions = MenuFlowActions::default();
    let enter_e = theme::ease_out_cubic(state.screen_enter_t);
    let screen_rect = ctx.content_rect();

    egui::Area::new(Id::unique("play_shell"))
        .order(Order::Middle)
        .fixed_pos(screen_rect.min)
        .default_size(screen_rect.size())
        .constrain(false)
        .movable(false)
        .show(ctx, |ui| {
            let mut shell_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(screen_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            shell_ui.shrink_clip_rect(screen_rect);

            draw_top_nav_panel(
                &mut shell_ui,
                TopNavTab::Play,
                state.profile,
                state.has_last_report,
                &mut actions,
            );

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(11, 14, 20, 232))
                        .inner_margin(egui::Margin::same(24)),
                )
                .show(&mut shell_ui, |ui| {
            ui.multiply_opacity(enter_e.clamp(0.15, 1.0));
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let avail_w = ui.available_width();
                    let max_w = avail_w.min(1040.0);
                    let side_pad = ((avail_w - max_w) * 0.5).max(0.0);

                    ui.horizontal(|ui| {
                        if side_pad > 0.0 {
                            ui.add_space(side_pad);
                        }
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(max_w);
                            ui.add_space(8.0);
                            ui.spacing_mut().item_spacing.x = 20.0;

                            ui.columns(2, |cols| {
                                // LEFT PANE: 6 clean spacious Drill Mode cards (52px height, 7px gap)
                                cols[0].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    let left_w = ui.available_width().max(180.0);
                                    ui.set_width(left_w);
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.spacing_mut().item_spacing.y = 7.0;

                                    ui.label(
                                        egui::RichText::new("DRILL MODES")
                                            .size(11.0)
                                            .strong()
                                            .color(theme::TEXT_META),
                                    );
                                    ui.add_space(2.0);

                                    let prev_drill = *state.drill_kind;
                                    for (idx, dk) in DrillKind::ALL.iter().enumerate() {
                                        let selected = std::mem::discriminant(state.drill_kind)
                                            == std::mem::discriminant(dk);
                                        let (title, subtitle) = mode_card_copy(*dk);
                                        let (card_rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(left_w, 52.0),
                                            egui::Sense::click(),
                                        );

                                        let target_t = if selected {
                                            1.0
                                        } else if resp.hovered() {
                                            0.55
                                        } else {
                                            0.0
                                        };
                                        let t = ui.ctx().animate_value_with_time(
                                            Id::unique(("mode_card_t", idx)),
                                            target_t,
                                            0.09,
                                        );
                                        let bg = theme::lerp_color(theme::CARD_BG, theme::SEL_BG, t);
                                        let border = theme::lerp_color(theme::CARD_BORDER, theme::SEL_BORDER, t);
                                        let p = ui.painter();
                                        p.rect_filled(card_rect, CornerRadius::same(8), bg);
                                        p.rect_stroke(
                                            card_rect,
                                            CornerRadius::same(8),
                                            Stroke::new(1.0, border),
                                            egui::StrokeKind::Inside,
                                        );

                                        if selected {
                                            let accent = Rect::from_min_max(
                                                Pos2::new(card_rect.left(), card_rect.top() + 8.0),
                                                Pos2::new(card_rect.left() + 2.5, card_rect.bottom() - 8.0),
                                            );
                                            p.rect_filled(accent, CornerRadius::same(1), theme::ACCENT_RED);
                                        }

                                        p.text(
                                            Pos2::new(card_rect.left() + 14.0, card_rect.top() + 11.0),
                                            Align2::LEFT_TOP,
                                            title,
                                            FontId::new(14.0, FontFamily::Proportional),
                                            if selected {
                                                theme::TEXT_PRIMARY
                                            } else {
                                                theme::lerp_color(theme::TEXT_PRIMARY, theme::TEXT_MUTED, 0.2)
                                            },
                                        );
                                        p.text(
                                            Pos2::new(card_rect.left() + 14.0, card_rect.bottom() - 11.0),
                                            Align2::LEFT_BOTTOM,
                                            subtitle,
                                            FontId::new(11.0, FontFamily::Proportional),
                                            theme::TEXT_MUTED,
                                        );

                                        let pb_label = if let Some(score) = state.drill_pbs[idx] {
                                            format!("PB {}", theme::format_commas_i32(score))
                                        } else {
                                            "—".to_owned()
                                        };
                                        p.text(
                                            Pos2::new(card_rect.right() - 14.0, card_rect.center().y),
                                            Align2::RIGHT_CENTER,
                                            pb_label,
                                            FontId::new(12.0, FontFamily::Monospace),
                                            if state.drill_pbs[idx].is_some() && selected {
                                                theme::TEXT_PRIMARY
                                            } else {
                                                theme::TEXT_META
                                            },
                                        );

                                        if resp.clicked() && !selected {
                                            *state.drill_kind = *dk;
                                        }
                                    }

                                    if *state.drill_kind != prev_drill {
                                        *state.bot_mode = state.drill_kind.default_bot_movement_mode();
                                        if matches!(state.drill_kind, DrillKind::Gridshot(_))
                                            || matches!(prev_drill, DrillKind::Gridshot(_))
                                        {
                                            *state.drill_goal = state.drill_kind.default_goal();
                                        }
                                        state.drill_changed = true;
                                        state.config_changed = true;
                                    }
                                });

                                // RIGHT PANE: Clean Setup & Launch Card (explicit top-down layout inside Frame)
                                cols[1].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let right_w = ui.available_width().max(220.0);
                                    ui.set_width(right_w);

                                    theme::card_frame().show(ui, |ui| {
                                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                            let inner_w = ui.available_width().max(160.0);
                                            ui.set_width(inner_w);
                                            ui.spacing_mut().item_spacing.y = 14.0;

                                            // Row 1 — GOAL (5-cell equal-width bar)
                                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.spacing_mut().item_spacing.y = 6.0;
                                                ui.label(
                                                    egui::RichText::new("GOAL")
                                                        .size(11.0)
                                                        .strong()
                                                        .color(theme::TEXT_META),
                                                );
                                                let goals = if matches!(state.drill_kind, DrillKind::Gridshot(_)) {
                                                    [
                                                        (DrillGoal::Timed(30), "30s"),
                                                        (DrillGoal::Timed(60), "60s"),
                                                        (DrillGoal::BotQuota(50), "50 Hits"),
                                                        (DrillGoal::BotQuota(100), "100 Hits"),
                                                        (DrillGoal::Endless, "Endless"),
                                                    ]
                                                } else {
                                                    [
                                                        (DrillGoal::BotQuota(30), "30 Bots"),
                                                        (DrillGoal::BotQuota(50), "50 Bots"),
                                                        (DrillGoal::BotQuota(100), "100 Bots"),
                                                        (DrillGoal::Timed(60), "60s"),
                                                        (DrillGoal::Endless, "Endless"),
                                                    ]
                                                };
                                                if theme::segmented_bar(
                                                    ui,
                                                    "play_goal",
                                                    &goals,
                                                    state.drill_goal,
                                                    30.0,
                                                ) {
                                                    state.config_changed = true;
                                                }
                                            });

                                            // Row 2 — WEAPON (4-cell equal-width bar with subtle vector weapon icon)
                                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.spacing_mut().item_spacing.y = 6.0;
                                                ui.label(
                                                    egui::RichText::new("WEAPON")
                                                        .size(11.0)
                                                        .strong()
                                                        .color(theme::TEXT_META),
                                                );
                                                let weapons = [
                                                    (WeaponId::Rifle, "Rifle"),
                                                    (WeaponId::Awp, "AWP"),
                                                    (WeaponId::Scout, "Scout"),
                                                ];
                                                let gap = 6.0_f32;
                                                let avail_w = ui.available_width().max(120.0);
                                                let cell_w = ((avail_w - gap * 2.0) / 3.0).max(52.0);
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = gap;
                                                    for (idx, &(w_id, label)) in weapons.iter().enumerate() {
                                                        let selected = *state.active_weapon == w_id;
                                                        let resp = ui.add_sized(
                                                            egui::vec2(cell_w, 42.0),
                                                            |ui: &mut egui::Ui| {
                                                                let (rect, resp) = ui.allocate_exact_size(
                                                                    egui::vec2(cell_w, 42.0),
                                                                    egui::Sense::click(),
                                                                );
                                                                let t = ui.ctx().animate_value_with_time(
                                                                    Id::unique(("wpn_sel_t", idx)),
                                                                    if selected {
                                                                        1.0
                                                                    } else if resp.hovered() {
                                                                        0.55
                                                                    } else {
                                                                        0.0
                                                                    },
                                                                    0.09,
                                                                );
                                                                let p = ui.painter();
                                                                p.rect_filled(
                                                                    rect,
                                                                    CornerRadius::same(6),
                                                                    theme::lerp_color(theme::CTRL_IDLE_BG, theme::SEL_BG, t),
                                                                );
                                                                p.rect_stroke(
                                                                    rect,
                                                                    CornerRadius::same(6),
                                                                    Stroke::new(
                                                                        1.0,
                                                                        theme::lerp_color(theme::CARD_BORDER, theme::SEL_BORDER, t),
                                                                    ),
                                                                    egui::StrokeKind::Inside,
                                                                );
                                                                if selected {
                                                                    p.rect_filled(
                                                                        Rect::from_min_max(
                                                                            Pos2::new(rect.left() + 8.0, rect.bottom() - 2.0),
                                                                            Pos2::new(rect.right() - 8.0, rect.bottom()),
                                                                        ),
                                                                        CornerRadius::same(1),
                                                                        theme::ACCENT_RED,
                                                                    );
                                                                }
                                                                let col = if selected {
                                                                    theme::TEXT_PRIMARY
                                                                } else {
                                                                    theme::TEXT_MUTED
                                                                };
                                                                let icon_rect = Rect::from_center_size(
                                                                    Pos2::new(rect.center().x, rect.top() + 13.0),
                                                                    egui::vec2(34.0, 11.0),
                                                                );
                                                                theme::draw_weapon_silhouette(p, icon_rect, w_id, col);
                                                                p.text(
                                                                    Pos2::new(rect.center().x, rect.bottom() - 10.0),
                                                                    Align2::CENTER_CENTER,
                                                                    label,
                                                                    FontId::new(11.5, FontFamily::Proportional),
                                                                    col,
                                                                );
                                                                resp
                                                            },
                                                        );
                                                        if resp.clicked() && !selected {
                                                            *state.active_weapon = w_id;
                                                            state.weapon_switched = true;
                                                            state.config_changed = true;
                                                        }
                                                    }
                                                });
                                            });

                                            // Row 3 & 4 — Gridshot Variant OR Bot Movement + Tier/Distance
                                            if let DrillKind::Gridshot(variant) = *state.drill_kind {
                                                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                                    ui.set_width(ui.available_width());
                                                    ui.spacing_mut().item_spacing.y = 6.0;
                                                    ui.label(
                                                        egui::RichText::new("GRIDSHOT VARIANT")
                                                            .size(11.0)
                                                            .strong()
                                                            .color(theme::TEXT_META),
                                                    );
                                                    let mut cur = variant;
                                                    let variants = [
                                                        (GridshotVariant::Speed, "Speed 3x3"),
                                                        (GridshotVariant::Ultimate, "Ultimate 4x4"),
                                                        (GridshotVariant::Precision, "Precision 5x5"),
                                                    ];
                                                    if theme::segmented_bar(
                                                        ui,
                                                        "play_gs_var",
                                                        &variants,
                                                        &mut cur,
                                                        32.0,
                                                    ) {
                                                        *state.drill_kind = DrillKind::Gridshot(cur);
                                                        state.drill_changed = true;
                                                        state.config_changed = true;
                                                    }
                                                });
                                            } else {
                                                // Row 3 — BOT MOVEMENT (3-cell equal-width bar)
                                                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                                    ui.set_width(ui.available_width());
                                                    ui.spacing_mut().item_spacing.y = 6.0;
                                                    ui.label(
                                                        egui::RichText::new("BOT MOVEMENT")
                                                            .size(11.0)
                                                            .strong()
                                                            .color(theme::TEXT_META),
                                                    );
                                                    let modes = [
                                                        (BotMovementMode::Static, "Static"),
                                                        (BotMovementMode::Strafe, "Strafe"),
                                                        (BotMovementMode::HumanizedPeeks, "Peeks"),
                                                    ];
                                                    if theme::segmented_bar(
                                                        ui,
                                                        "play_bot_mode",
                                                        &modes,
                                                        state.bot_mode,
                                                        30.0,
                                                    ) {
                                                        state.drill_changed = true;
                                                        state.config_changed = true;
                                                    }
                                                });

                                                // Row 4 — TIER & DISTANCE (2 clean equal-width dropdowns in 1 row)
                                                ui.columns(2, |tier_cols| {
                                                    tier_cols[0].with_layout(
                                                        egui::Layout::top_down(egui::Align::Min),
                                                        |ui| {
                                                            ui.set_width(ui.available_width());
                                                            ui.spacing_mut().item_spacing.y = 6.0;
                                                            ui.label(
                                                                egui::RichText::new("TIER")
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(theme::TEXT_META),
                                                            );
                                                            egui::ComboBox::from_id_salt("tier_combo")
                                                                .width(ui.available_width())
                                                                .selected_text(state.rank_tier.label())
                                                                .show_ui(ui, |ui| {
                                                                    for t in RankTierBand::ALL {
                                                                        if ui
                                                                            .selectable_value(state.rank_tier, t, t.label())
                                                                            .changed()
                                                                        {
                                                                            state.config_changed = true;
                                                                        }
                                                                    }
                                                                });
                                                        },
                                                    );

                                                    tier_cols[1].with_layout(
                                                        egui::Layout::top_down(egui::Align::Min),
                                                        |ui| {
                                                            ui.set_width(ui.available_width());
                                                            ui.spacing_mut().item_spacing.y = 6.0;
                                                            ui.label(
                                                                egui::RichText::new("DISTANCE")
                                                                    .size(11.0)
                                                                    .strong()
                                                                    .color(theme::TEXT_META),
                                                            );
                                                            if let DrillKind::AngleHold(preset) = *state.drill_kind {
                                                                let mut sel = preset;
                                                                egui::ComboBox::from_id_salt("dist_combo")
                                                                    .width(ui.available_width())
                                                                    .selected_text(sel.label())
                                                                    .show_ui(ui, |ui| {
                                                                        for p in AngleHoldPreset::ALL {
                                                                            if ui
                                                                                .selectable_value(&mut sel, p, p.label())
                                                                                .changed()
                                                                            {
                                                                                *state.drill_kind = DrillKind::AngleHold(sel);
                                                                                state.drill_changed = true;
                                                                                state.config_changed = true;
                                                                            }
                                                                        }
                                                                    });
                                                            } else {
                                                                ui.add_enabled_ui(false, |ui| {
                                                                    egui::ComboBox::from_id_salt("dist_combo_fixed")
                                                                        .width(ui.available_width())
                                                                        .selected_text("Arena Preset")
                                                                        .show_ui(ui, |_ui| {});
                                                                });
                                                            }
                                                        },
                                                    );
                                                });
                                            }

                                            // Row 5 — Collapsible Advanced Options Drawer (140 ms reveal, collapsed by default)
                                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.spacing_mut().item_spacing.y = 8.0;
                                                let arrow = if *state.advanced_options_open { "▾" } else { "▸" };
                                                let hdr_resp = ui.add(
                                                    egui::Button::new(
                                                        egui::RichText::new(format!("Advanced Options {arrow}"))
                                                            .size(12.0)
                                                            .color(theme::TEXT_MUTED),
                                                    )
                                                    .frame(false),
                                                );
                                                if hdr_resp.clicked() {
                                                    *state.advanced_options_open = !*state.advanced_options_open;
                                                }

                                                let adv_t = ui.ctx().animate_bool_with_time(
                                                    Id::unique("adv_options_drawer_t"),
                                                    *state.advanced_options_open,
                                                    0.14,
                                                );
                                                if adv_t > 0.01 {
                                                    let est_h = if matches!(state.drill_kind, DrillKind::AngleHold(_)) {
                                                        118.0
                                                    } else {
                                                        90.0
                                                    };
                                                    let vis_h = (est_h * adv_t).max(1.0);
                                                    let (drawer_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(ui.available_width(), vis_h),
                                                        egui::Sense::hover(),
                                                    );
                                                    let mut child_ui = ui.new_child(
                                                        UiBuilder::new()
                                                            .max_rect(drawer_rect)
                                                            .layout(egui::Layout::top_down(egui::Align::Min)),
                                                    );
                                                    child_ui.set_clip_rect(drawer_rect);
                                                    child_ui.multiply_opacity(adv_t.clamp(0.0, 1.0));
                                                    child_ui.spacing_mut().item_spacing.y = 8.0;

                                                    let armor_items = [
                                                        (ArmorRule::Standard150, "150 HP"),
                                                        (ArmorRule::Light100, "100 HP"),
                                                        (ArmorRule::OneTapHsOnly, "HS Only"),
                                                    ];
                                                    theme::segmented_bar(
                                                        &mut child_ui,
                                                        "adv_armor",
                                                        &armor_items,
                                                        state.armor_rule,
                                                        26.0,
                                                    );

                                                    child_ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new("Peeker Ping")
                                                                .size(12.0)
                                                                .color(theme::TEXT_MUTED),
                                                        );
                                                        ui.add(
                                                            egui::Slider::new(state.peeker_latency_ms, 0..=120)
                                                                .suffix(" ms"),
                                                        );
                                                    });
                                                    if matches!(state.drill_kind, DrillKind::AngleHold(_)) {
                                                        child_ui.checkbox(
                                                            state.allow_free_move_hold,
                                                            "Allow Free Movement (Angle Hold)",
                                                        );
                                                    }
                                                }
                                            });

                                            // Bottom — Summary + Full-Width 46px START DRILL CTA + Quiet Hotkey Hint
                                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.spacing_mut().item_spacing.y = 8.0;
                                                let pb_note = state.selected_mode_pb.map_or_else(
                                                    || "No PB".to_owned(),
                                                    |pb| format!("PB {}", theme::format_commas_i32(pb.best_score)),
                                                );
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} · {} · {} · {} · {pb_note}",
                                                        state.drill_goal.short_label(),
                                                        state.active_weapon.name(),
                                                        state.bot_mode.label(),
                                                        state.rank_tier.label(),
                                                    ))
                                                    .size(11.5)
                                                    .monospace()
                                                    .color(theme::TEXT_MUTED),
                                                );

                                                let cta_w = ui.available_width();
                                                if theme::primary_cta_button(
                                                    ui,
                                                    "start_drill_cta",
                                                    "START DRILL",
                                                    egui::vec2(cta_w, 46.0),
                                                ) {
                                                    actions.start_drill = true;
                                                }

                                                ui.centered_and_justified(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(
                                                            "F2 Restart · R Reload · F3 Bot Strafe · Esc Pause",
                                                        )
                                                        .size(11.0)
                                                        .color(theme::TEXT_META),
                                                    );
                                                });
                                            });
                                        });
                                    });
                                });
                            });
                        });
                    });
                });
        });

            ui.expand_to_include_rect(screen_rect);
        });

    actions
}

/// Dedicated `PLAYLISTS` workspace housing curated warmup playlists, 3-Min Placement Calibration, and Promotion Trials.
pub fn draw_playlists_screen(
    ctx: &egui::Context,
    profile: &PlayerProfile,
    has_last_report: bool,
    screen_enter_t: f32,
) -> MenuFlowActions {
    let mut actions = MenuFlowActions::default();
    let enter_e = theme::ease_out_cubic(screen_enter_t);
    let screen_rect = ctx.content_rect();

    egui::Area::new(Id::unique("playlists_shell"))
        .order(Order::Middle)
        .fixed_pos(screen_rect.min)
        .default_size(screen_rect.size())
        .constrain(false)
        .movable(false)
        .show(ctx, |ui| {
            let mut shell_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(screen_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            shell_ui.shrink_clip_rect(screen_rect);

            draw_top_nav_panel(
                &mut shell_ui,
                TopNavTab::Playlists,
                profile,
                has_last_report,
                &mut actions,
            );

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(11, 14, 20, 232))
                        .inner_margin(egui::Margin::same(24)),
                )
                .show(&mut shell_ui, |ui| {
            ui.multiply_opacity(enter_e.clamp(0.15, 1.0));
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let avail_w = ui.available_width();
                    let max_w = avail_w.min(1040.0);
                    let side_pad = ((avail_w - max_w) * 0.5).max(0.0);

                    ui.horizontal(|ui| {
                        if side_pad > 0.0 {
                            ui.add_space(side_pad);
                        }
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(max_w);
                            ui.add_space(8.0);
                            ui.spacing_mut().item_spacing.x = 20.0;

                            ui.columns(2, |cols| {
                                cols[0].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.set_width(ui.available_width());
                                    ui.spacing_mut().item_spacing.y = 10.0;

                                    ui.label(
                                        egui::RichText::new("WARMUP PLAYLISTS")
                                            .size(11.0)
                                            .strong()
                                            .color(theme::TEXT_META),
                                    );

                                    for (idx, preset) in WarmupPlaylistPreset::ALL.iter().enumerate() {
                                        theme::card_frame().show(ui, |ui| {
                                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                                let card_w = ui.available_width();
                                                ui.set_width(card_w);
                                                ui.horizontal(|ui| {
                                                    let text_w = (card_w - 98.0).max(140.0);
                                                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                                        ui.set_width(text_w);
                                                        ui.label(
                                                            egui::RichText::new(preset.label())
                                                                .size(14.5)
                                                                .strong()
                                                                .color(theme::TEXT_PRIMARY),
                                                        );
                                                        let desc = match preset {
                                                            WarmupPlaylistPreset::CompetitiveWarmup => {
                                                                "Micro-Adjust -> Deadzone -> Angle Clear -> Peek Defense"
                                                            }
                                                            WarmupPlaylistPreset::PeekDefenseFocus => {
                                                                "Close 12m -> Standard 18m -> Long 30m hold cadence"
                                                            }
                                                            WarmupPlaylistPreset::RadiantGauntlet => {
                                                                "High-tempo strafe, deep angles, and multi-corner slicing"
                                                            }
                                                        };
                                                        ui.label(
                                                            egui::RichText::new(desc)
                                                                .size(12.0)
                                                                .color(theme::TEXT_MUTED),
                                                        );
                                                    });
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(egui::Align::Center),
                                                        |ui| {
                                                            if theme::subtle_button(
                                                                ui,
                                                                match idx {
                                                                    0 => "pl_0",
                                                                    1 => "pl_1",
                                                                    _ => "pl_2",
                                                                },
                                                                "Launch",
                                                                egui::vec2(88.0, 32.0),
                                                            ) {
                                                                actions.start_playlist = Some(*preset);
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                        });
                                    }
                                });

                                cols[1].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.set_width(ui.available_width());
                                    ui.spacing_mut().item_spacing.y = 12.0;

                                    ui.label(
                                        egui::RichText::new("RANKED EVALUATION")
                                            .size(11.0)
                                            .strong()
                                            .color(theme::TEXT_META),
                                    );

                                    theme::card_frame().show(ui, |ui| {
                                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.spacing_mut().item_spacing.y = 10.0;
                                            ui.label(
                                                egui::RichText::new("3-Minute Placement Calibration")
                                                    .size(15.0)
                                                    .strong()
                                                    .color(theme::TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                egui::RichText::new(if profile.calibrated {
                                                    "Re-benchmark across 3 stages: Micro-Flick, Counter-Strafe, and Peek Defense."
                                                } else {
                                                    "Uncalibrated — complete 3x60s benchmark stages to receive your initial Competitive Rank."
                                                })
                                                .size(12.5)
                                                .color(theme::TEXT_MUTED),
                                            );
                                            let cta_w = ui.available_width();
                                            if theme::primary_cta_button(
                                                ui,
                                                "start_cal_btn",
                                                "Start Calibration",
                                                egui::vec2(cta_w, 40.0),
                                            ) {
                                                actions.start_calibration = true;
                                            }
                                        });
                                    });

                                    theme::card_frame().show(ui, |ui| {
                                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.spacing_mut().item_spacing.y = 10.0;
                                            ui.label(
                                                egui::RichText::new("60s Promotion Trial")
                                                    .size(15.0)
                                                    .strong()
                                                    .color(theme::TEXT_PRIMARY),
                                            );
                                            if profile.pending_trial_target_rank.is_some() {
                                                ui.label(
                                                    egui::RichText::new(
                                                        "Promotion boundary reached — pass HS%, Deadzone, and TTK gates.",
                                                    )
                                                    .size(12.5)
                                                    .color(theme::ACCENT_AMBER),
                                                );
                                                let cta_w = ui.available_width();
                                                if theme::primary_cta_button(
                                                    ui,
                                                    "start_trial_btn",
                                                    "Launch Promotion Trial",
                                                    egui::vec2(cta_w, 40.0),
                                                ) {
                                                    actions.start_promotion_trial = true;
                                                }
                                            } else {
                                                ui.label(
                                                    egui::RichText::new(
                                                        "Unlocks automatically at 99 RR on major tier boundaries.",
                                                    )
                                                    .size(12.5)
                                                    .color(theme::TEXT_META),
                                                );
                                            }
                                        });
                                    });
                                });
                            });
                        });
                    });
                });
        });

            ui.expand_to_include_rect(screen_rect);
        });

    actions
}

/// Renders the compact 320px opaque Pause Modal (`ESC` during `ActiveDrill`) with 120 ms slide-in.
pub fn draw_pause_modal(
    ctx: &egui::Context,
    bot_mode: &mut BotMovementMode,
    bot_mode_changed: &mut bool,
    screen_enter_t: f32,
) -> MenuFlowActions {
    let mut actions = MenuFlowActions::default();
    theme::draw_backdrop(ctx, theme::modal_scrim());

    let enter_e = theme::ease_out_cubic(screen_enter_t);
    let slide_y = (1.0 - enter_e) * 6.0;

    egui::Window::new("PAUSED")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(theme::card_frame())
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, slide_y))
        .fixed_size(egui::vec2(320.0, 340.0))
        .show(ctx, |ui| {
            ui.multiply_opacity(enter_e.clamp(0.15, 1.0));
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(
                egui::RichText::new("PAUSED")
                    .size(16.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
            );

            let btn_w = ui.available_width();
            if theme::primary_cta_button(ui, "pause_resume", "Resume Drill", egui::vec2(btn_w, 38.0)) {
                actions.resume = true;
            }
            if theme::subtle_button(ui, "pause_restart", "Restart Drill  (R / F2)", egui::vec2(btn_w, 34.0)) {
                actions.restart = true;
            }

            ui.label(egui::RichText::new("BOT MOVEMENT (F3)").size(10.5).strong().color(theme::TEXT_META));
            let modes = [
                (BotMovementMode::Static, "Static"),
                (BotMovementMode::Strafe, "Strafe"),
                (BotMovementMode::HumanizedPeeks, "Peeks"),
            ];
            if theme::segmented_bar(ui, "pause_bot_mode", &modes, bot_mode, 28.0) {
                *bot_mode_changed = true;
            }

            if theme::subtle_button(ui, "pause_finish", "Finish & View Report", egui::vec2(btn_w, 34.0)) {
                actions.finish_and_report = true;
            }
            if theme::subtle_button(ui, "pause_settings", "Settings", egui::vec2(btn_w, 34.0)) {
                actions.open_settings = true;
            }
            if theme::subtle_button(ui, "pause_exit", "Exit to Main Menu", egui::vec2(btn_w, 34.0)) {
                actions.exit_to_main_menu = true;
            }
        });

    actions
}

/// Renders the dedicated 4-tab `AppScreen::Settings` screen with zero bleed-through and 120 ms entrance.
pub fn draw_settings_screen(ctx: &egui::Context, state: &mut SettingsMenuMut<'_>) {
    let enter_e = theme::ease_out_cubic(state.screen_enter_t);
    let screen_rect = ctx.content_rect();

    egui::Area::new(Id::unique("settings_shell"))
        .order(Order::Middle)
        .fixed_pos(screen_rect.min)
        .default_size(screen_rect.size())
        .constrain(false)
        .movable(false)
        .show(ctx, |ui| {
            let mut shell_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(screen_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            shell_ui.shrink_clip_rect(screen_rect);

            if !state.opened_from_pause {
                let mut nav_actions = MenuFlowActions::default();
                draw_top_nav_panel(
                    &mut shell_ui,
                    TopNavTab::Settings,
                    state.profile,
                    state.has_last_report,
                    &mut nav_actions,
                );
                state.nav_screen = nav_actions.nav_screen;
                state.open_last_report = nav_actions.open_last_report;
                state.quit_app = nav_actions.quit_app;
            }

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(11, 14, 20, 232))
                        .inner_margin(egui::Margin::same(24)),
                )
                .show(&mut shell_ui, |ui| {
            ui.multiply_opacity(enter_e.clamp(0.15, 1.0));
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let avail_w = ui.available_width();
                    let max_w = avail_w.min(900.0);
                    let side_pad = ((avail_w - max_w) * 0.5).max(0.0);

                    ui.horizontal(|ui| {
                        if side_pad > 0.0 {
                            ui.add_space(side_pad);
                        }
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(max_w);
                            ui.add_space(8.0);

                            theme::card_frame().show(ui, |ui| {
                                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.spacing_mut().item_spacing.y = 14.0;

                                    if state.opened_from_pause {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new("SETTINGS")
                                                    .size(18.0)
                                                    .strong()
                                                    .color(theme::TEXT_PRIMARY),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if theme::subtle_button(
                                                        ui,
                                                        "settings_back",
                                                        "Back to Pause",
                                                        egui::vec2(124.0, 30.0),
                                                    ) {
                                                        state.back_requested = true;
                                                    }
                                                },
                                            );
                                        });
                                    }

                                    // 4 Equal-Width Tabs: Controls | Crosshair | Video | Audio
                                    let tabs = [
                                        (SettingsTab::ControlsSens, "Controls"),
                                        (SettingsTab::Crosshair, "Crosshair"),
                                        (SettingsTab::VideoVisuals, "Video"),
                                        (SettingsTab::Audio, "Audio"),
                                    ];
                                    theme::segmented_bar(
                                        ui,
                                        "settings_tabs",
                                        &tabs,
                                        state.active_tab,
                                        32.0,
                                    );

                                    match *state.active_tab {
                    SettingsTab::ControlsSens => {
                        let sens = &mut *state.sens_mapper;
                        let conv = &mut *state.dpi_converter;
                        let mut conv_changed = false;

                        ui.label(egui::RichText::new("CROSS-DEVICE DPI CONVERTER (EXACT CM/360 PARITY)").size(11.0).strong().color(theme::TEXT_META));
                        ui.horizontal(|ui| {
                            ui.label("VALORANT Sens:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut conv.val_sens)
                                        .speed(0.001)
                                        .range(0.05..=5.0)
                                        .fixed_decimals(3),
                                )
                                .changed()
                            {
                                conv_changed = true;
                            }
                            ui.add_space(12.0);
                            ui.label("Main Mouse DPI:");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut conv.main_mouse_dpi)
                                        .speed(50)
                                        .range(100..=12800),
                                )
                                .changed()
                            {
                                conv_changed = true;
                            }
                            ui.add_space(14.0);
                            ui.label(
                                egui::RichText::new(format!("eDPI: {:.0}", conv.edpi()))
                                    .monospace()
                                    .color(theme::TEXT_MUTED),
                            );
                            ui.add_space(8.0);
                            ui.colored_label(
                                theme::ACCENT_MINT,
                                egui::RichText::new(format!("cm/360: {:.2} cm", sens.cm_per_360())).monospace(),
                            );
                        });

                        if ui
                            .checkbox(
                                &mut conv.use_different_mouse,
                                "Using a Different Mouse / System (Alternate Mouse / Laptop DPI Mode)",
                            )
                            .changed()
                        {
                            conv_changed = true;
                        }

                        if conv.use_different_mouse {
                            ui.horizontal(|ui| {
                                ui.label("Current Mouse DPI:");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut conv.current_mouse_dpi)
                                            .speed(50)
                                            .range(100..=12800),
                                    )
                                    .changed()
                                {
                                    conv_changed = true;
                                }
                                ui.add_space(8.0);
                                let dpi_presets = [
                                    (400_u32, "400"),
                                    (800, "800"),
                                    (1000, "1000"),
                                    (1200, "1200"),
                                    (1600, "1600"),
                                    (3200, "3200"),
                                ];
                                if theme::segmented_bar(ui, "dpi_presets", &dpi_presets, &mut conv.current_mouse_dpi, 24.0) {
                                    conv_changed = true;
                                }
                            });

                            theme::sub_card_frame().show(ui, |ui| {
                                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Converted Sens: {:.3}  ·  Exact {:.2} cm/360 Match",
                                            conv.effective_sens(),
                                            sens.cm_per_360()
                                        ))
                                        .monospace()
                                        .size(12.5)
                                        .color(theme::ACCENT_MINT),
                                    );
                                });
                            });
                        }

                        if conv_changed {
                            conv.sync_to_settings(&mut sens.settings);
                        }

                        ui.horizontal(|ui| {
                            ui.label("ADS Mult:");
                            ui.add(
                                egui::DragValue::new(&mut sens.settings.ads_multiplier)
                                    .speed(0.001)
                                    .range(0.1..=3.0)
                                    .fixed_decimals(3),
                            );
                            ui.add_space(8.0);
                            ui.label("Scope Mult:");
                            ui.add(
                                egui::DragValue::new(&mut sens.settings.scoped_multiplier)
                                    .speed(0.001)
                                    .range(0.1..=3.0)
                                    .fixed_decimals(3),
                            );
                            ui.add_space(12.0);
                            ui.checkbox(&mut sens.settings.y_invert, "Y-Invert");
                        });

                        ui.separator();
                        ui.label(egui::RichText::new("WEAPON & DRILL BEHAVIOR").size(11.0).strong().color(theme::TEXT_META));
                        ui.checkbox(
                            &mut state.prefs.operator_auto_rescope,
                            "Sniper Auto-Rescope after Shot (AWP / Scout — Default: ON)",
                        );
                        ui.checkbox(
                            &mut state.prefs.operator_hold_to_scope,
                            "Sniper Hold-to-Scope (Right Mouse Held)",
                        );
                        ui.checkbox(
                            &mut state.prefs.infinite_ammo_drills,
                            "Infinite Ammo in Drills (Disable for magazine reload cadence)",
                        );
                    }
                    SettingsTab::Crosshair => {
                        ui.label(egui::RichText::new("VALORANT CROSSHAIR PROFILE").size(11.0).strong().color(theme::TEXT_META));
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(state.crosshair_code_input);
                            if theme::subtle_button(ui, "ch_import", "Import", egui::vec2(76.0, 28.0)) {
                                match ValorantCrosshair::from_code(state.crosshair_code_input) {
                                    Ok(parsed) => {
                                        *state.crosshair = parsed;
                                        *state.crosshair_toast =
                                            Some(("Crosshair imported cleanly".to_owned(), false));
                                    }
                                    Err(err) => {
                                        *state.crosshair_toast = Some((format!("Invalid code: {err}"), true));
                                    }
                                }
                            }
                            if theme::subtle_button(ui, "ch_export", "Export", egui::vec2(76.0, 28.0)) {
                                *state.crosshair_code_input = state.crosshair.to_code();
                                *state.crosshair_toast =
                                    Some(("Exported canonical code".to_owned(), false));
                            }
                        });
                        if let Some((msg, is_err)) = state.crosshair_toast {
                            ui.colored_label(
                                if *is_err { theme::ACCENT_RED } else { theme::ACCENT_MINT },
                                msg.as_str(),
                            );
                        }

                        ui.horizontal(|ui| {
                            ui.checkbox(
                                &mut state.prefs.crosshair_preview_error,
                                "Preview Live Movement Error Expansion",
                            );
                            if state.prefs.crosshair_preview_error {
                                ui.add(
                                    egui::Slider::new(&mut state.prefs.crosshair_preview_move_deg, 0.0..=6.0)
                                        .suffix("°"),
                                );
                            }
                        });

                        let (preview_rect, _) =
                            ui.allocate_exact_size(egui::vec2(280.0, 144.0), egui::Sense::hover());
                        let p = ui.painter_at(preview_rect);
                        p.rect_filled(preview_rect, CornerRadius::same(8), theme::CTRL_IDLE_BG);
                        p.rect_stroke(
                            preview_rect,
                            CornerRadius::same(8),
                            Stroke::new(1.0, theme::CARD_BORDER),
                            egui::StrokeKind::Inside,
                        );
                        let preview_move = if state.prefs.crosshair_preview_error {
                            state.prefs.crosshair_preview_move_deg
                        } else {
                            0.0
                        };
                        crosshair::render_crosshair(
                            &p,
                            preview_rect,
                            ctx.pixels_per_point(),
                            state.crosshair,
                            CrosshairErrorState {
                                movement_error_deg: preview_move,
                                firing_error_deg: 0.0,
                                is_ads: false,
                                is_sniper_scoped: false,
                                scope_alpha: 0.0,
                                pixels_per_degree: 14.0,
                            },
                        );
                    }
                    SettingsTab::VideoVisuals => {
                        let g = &mut *state.graphics;
                        let prev_g = *g;
                        ui.label(egui::RichText::new("DISPLAY & RENDERING").size(11.0).strong().color(theme::TEXT_META));

                        let present_items = [
                            (PresentModeSetting::Immediate, "Immediate"),
                            (PresentModeSetting::Mailbox, "Mailbox"),
                            (PresentModeSetting::Fifo, "VSync"),
                        ];
                        ui.horizontal(|ui| {
                            ui.label("Present Mode:");
                            theme::segmented_bar(ui, "vid_present", &present_items, &mut g.present_mode, 28.0);
                        });

                        let fps_items = [
                            (FpsCap::Uncapped, "Uncapped"),
                            (FpsCap::Fps144, "144 FPS"),
                            (FpsCap::Fps240, "240 FPS"),
                            (FpsCap::Fps300, "300 FPS"),
                            (FpsCap::Fps400, "400 FPS"),
                        ];
                        ui.horizontal(|ui| {
                            ui.label("FPS Cap:");
                            theme::segmented_bar(ui, "vid_fps", &fps_items, state.fps_cap, 28.0);
                        });

                        let scale_items = [
                            (RenderScale::P75, "75%"),
                            (RenderScale::P85, "85%"),
                            (RenderScale::P100, "100%"),
                        ];
                        ui.columns(2, |cols| {
                            cols[0].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_width(ui.available_width());
                                ui.label("Render Scale:");
                                theme::segmented_bar(ui, "vid_scale", &scale_items, &mut g.render_scale, 28.0);
                            });
                            cols[1].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_width(ui.available_width());
                                ui.label("Enemy Highlight:");
                                let hl_items = [
                                    (EnemyHighlightColor::Red, "Red"),
                                    (EnemyHighlightColor::Purple, "Purple"),
                                    (EnemyHighlightColor::Yellow, "Yellow"),
                                ];
                                theme::segmented_bar(ui, "vid_hl", &hl_items, &mut g.enemy_highlight, 28.0);
                            });
                        });

                        ui.columns(2, |cols| {
                            cols[0].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_width(ui.available_width());
                                ui.label("Shadows:");
                                let sh_items = [(ShadowMode::Off, "Off"), (ShadowMode::Simple, "Simple")];
                                theme::segmented_bar(ui, "vid_shadow", &sh_items, &mut g.shadows, 28.0);
                            });
                            cols[1].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_width(ui.available_width());
                                ui.label("MSAA:");
                                if state.supports_msaa_4x {
                                    let m = [(MsaaMode::Off, "Off"), (MsaaMode::X2, "2x"), (MsaaMode::X4, "4x")];
                                    theme::segmented_bar(ui, "vid_msaa4", &m, &mut g.msaa, 28.0);
                                } else if state.supports_msaa_2x {
                                    let m = [(MsaaMode::Off, "Off"), (MsaaMode::X2, "2x")];
                                    theme::segmented_bar(ui, "vid_msaa2", &m, &mut g.msaa, 28.0);
                                } else {
                                    let m = [(MsaaMode::Off, "Off")];
                                    theme::segmented_bar(ui, "vid_msaa1", &m, &mut g.msaa, 28.0);
                                }
                            });
                        });

                        ui.checkbox(&mut g.show_viewmodel, "Show First-Person Weapon Viewmodel");
                        ui.checkbox(&mut g.left_handed_viewmodel, "Left-Handed Viewmodel");
                        ui.checkbox(&mut g.show_velocity_pill, "Show Live Velocity / Deadzone Indicator in HUD");
                        ui.checkbox(&mut g.camera_shake_enabled, "Subtle Reload & Bolt Camera Shake");
                        ui.add_space(4.0);
                        ui.add(
                            egui::Slider::new(&mut state.prefs.hud_scale_mult, 0.80..=1.50)
                                .text("HUD Scale")
                                .suffix("x")
                                .fixed_decimals(2),
                        );
                        if *g != prev_g {
                            state.graphics_changed = true;
                        }
                    }
                    SettingsTab::Audio => {
                        ui.label(egui::RichText::new("PROCEDURAL & OVERRIDE AUDIO").size(11.0).strong().color(theme::TEXT_META));
                        let prev_vol = *state.audio_volume;
                        let prev_mute = *state.audio_muted;
                        ui.horizontal(|ui| {
                            ui.add(egui::Slider::new(state.audio_volume, 0.0..=1.0).text("Master Volume"));
                            ui.checkbox(state.audio_muted, "Mute");
                        });
                        if (*state.audio_volume - prev_vol).abs() > 1e-4 || *state.audio_muted != prev_mute {
                            state.audio_changed = true;
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "Device: {}  ·  Custom WAV Overrides: {}",
                                state.audio_device_label, state.audio_overrides_loaded
                            ))
                            .size(12.0)
                            .color(theme::TEXT_MUTED),
                        );
                        ui.horizontal(|ui| {
                            if theme::subtle_button(ui, "aud_shot", "Test Shot", egui::vec2(100.0, 30.0)) {
                                state.test_audio_clip = Some(SoundClipId::from_weapon(state.preview_weapon));
                            }
                            if theme::subtle_button(ui, "aud_bolt", "Test Bolt", egui::vec2(100.0, 30.0)) {
                                state.test_audio_clip = Some(if state.preview_weapon == WeaponId::Scout {
                                    SoundClipId::ScoutBolt
                                } else {
                                    SoundClipId::AwpBolt
                                });
                            }
                            if theme::subtle_button(ui, "aud_kar", "Test Karambit", egui::vec2(114.0, 30.0)) {
                                state.test_audio_clip = Some(SoundClipId::KarambitDraw);
                            }
                            if theme::subtle_button(ui, "aud_hs", "Test HS Ding", egui::vec2(114.0, 30.0)) {
                                state.test_audio_clip = Some(SoundClipId::HeadshotDing);
                            }
                        });
                    }
                                    }
                                });
                            });
                        });
                    });
                });
        });

            ui.expand_to_include_rect(screen_rect);
        });
}

#[cfg(test)]
mod tests {
    use super::{AppScreen, theme};

    #[test]
    fn egui_default_fonts_are_embedded_for_all_families() {
        let defs = egui::FontDefinitions::default();
        assert!(
            !defs.font_data.is_empty(),
            "egui default_fonts feature must populate FontDefinitions::font_data"
        );
        let prop = defs
            .families
            .get(&egui::FontFamily::Proportional)
            .map_or(0, Vec::len);
        let mono = defs
            .families
            .get(&egui::FontFamily::Monospace)
            .map_or(0, Vec::len);
        assert!(prop > 0, "Proportional font family must have fallback glyphs");
        assert!(mono > 0, "Monospace font family must have fallback glyphs");
    }

    #[test]
    fn app_screen_transitions_and_cursor_policies_match_spec() {
        assert!(!AppScreen::MainMenu.should_lock_cursor());
        assert!(!AppScreen::Playlists.should_lock_cursor());
        assert!(!AppScreen::MainMenu.should_tick_sim());
        assert!(AppScreen::ActiveDrill.should_lock_cursor());
        assert!(AppScreen::ActiveDrill.should_tick_sim());
        assert_eq!(AppScreen::ActiveDrill.on_escape(), AppScreen::Paused);
        assert_eq!(AppScreen::Paused.on_escape(), AppScreen::ActiveDrill);
        assert_eq!(AppScreen::Replay.on_escape(), AppScreen::PostRunReport);
        assert_eq!(AppScreen::Playlists.on_escape(), AppScreen::MainMenu);
        assert_eq!(AppScreen::Career.on_escape(), AppScreen::MainMenu);
        assert!(!AppScreen::Settings.should_lock_cursor());
        assert!(!AppScreen::Career.should_tick_sim());
        assert_eq!(theme::format_commas_i32(64200), "64,200");
        assert_eq!(theme::format_commas_i32(-150), "-150");
    }
}
