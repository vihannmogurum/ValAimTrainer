use std::fmt::Write as _;

use egui::{Color32, Painter, Pos2, Rect, Stroke};
use thiserror::Error;

/// Errors emitted while parsing a VALORANT crosshair profile code.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CrosshairParseError {
    #[error("crosshair code is empty")]
    Empty,

    #[error("unsupported crosshair format version '{0}' (expected '0')")]
    UnsupportedVersion(String),

    #[error("missing value for crosshair key '{0}'")]
    MissingValue(String),

    #[error("invalid numeric value '{value}' for key '{key}'")]
    InvalidNumber { key: String, value: String },

    #[error("invalid boolean flag '{value}' for key '{key}' (expected 0 or 1)")]
    InvalidBool { key: String, value: String },

    #[error("invalid color preset '{0}' (expected 0..=8)")]
    InvalidColorPreset(u8),

    #[error("invalid custom hex color '{0}' (expected 6 or 8 hex digits)")]
    InvalidCustomHex(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrosshairColorPreset {
    White = 0,
    Green = 1,
    YellowGreen = 2,
    GreenYellow = 3,
    Yellow = 4,
    Cyan = 5,
    Pink = 6,
    Red = 7,
    Custom = 8,
}

impl CrosshairColorPreset {
    pub fn from_u8(v: u8) -> Result<Self, CrosshairParseError> {
        match v {
            0 => Ok(Self::White),
            1 => Ok(Self::Green),
            2 => Ok(Self::YellowGreen),
            3 => Ok(Self::GreenYellow),
            4 => Ok(Self::Yellow),
            5 => Ok(Self::Cyan),
            6 => Ok(Self::Pink),
            7 => Ok(Self::Red),
            8 => Ok(Self::Custom),
            _ => Err(CrosshairParseError::InvalidColorPreset(v)),
        }
    }

    #[must_use]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Self::White => [255, 255, 255],
            Self::Green => [0, 255, 0],
            Self::YellowGreen => [127, 255, 0],
            Self::GreenYellow => [223, 255, 0],
            Self::Yellow => [255, 255, 0],
            Self::Cyan => [0, 255, 255],
            Self::Pink => [255, 0, 255],
            Self::Red => [255, 0, 0],
            Self::Custom => [255, 255, 255],
        }
    }
}

/// Line group parameters for Inner (`0*`) or Outer (`1*`) crosshair arms.
#[derive(Debug, Clone, PartialEq)]
pub struct CrosshairLineGroup {
    pub show: bool,
    pub thickness: f32,
    pub length: f32,
    pub vertical_length: Option<f32>,
    pub offset: f32,
    pub opacity: f32,
    pub movement_error: bool,
    pub firing_error: bool,
    pub movement_error_scale: f32,
    pub firing_error_scale: f32,
}

impl CrosshairLineGroup {
    #[must_use]
    pub const fn inner_default() -> Self {
        Self {
            show: true,
            thickness: 2.0,
            length: 6.0,
            vertical_length: None,
            offset: 3.0,
            opacity: 0.8,
            movement_error: false,
            firing_error: true,
            movement_error_scale: 1.0,
            firing_error_scale: 1.0,
        }
    }

    #[must_use]
    pub const fn outer_default() -> Self {
        Self {
            show: true,
            thickness: 2.0,
            length: 2.0,
            vertical_length: None,
            offset: 10.0,
            opacity: 0.35,
            movement_error: true,
            firing_error: true,
            movement_error_scale: 1.0,
            firing_error_scale: 1.0,
        }
    }
}

/// Primary (`P`) or ADS (`A`) reticle definition matching VALORANT's exact implicit defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct ReticleStyle {
    pub color: CrosshairColorPreset,
    pub custom_rgba: [u8; 4],
    pub outlines: bool,
    pub outline_thickness: f32,
    pub outline_opacity: f32,
    pub center_dot: bool,
    pub center_dot_thickness: f32,
    pub center_dot_opacity: f32,
    pub fade_on_firing_error: bool,
    pub override_firing_error_offset: bool,
    pub show_spectated: bool,
    pub inner: CrosshairLineGroup,
    pub outer: CrosshairLineGroup,
}

impl Default for ReticleStyle {
    fn default() -> Self {
        Self {
            color: CrosshairColorPreset::White,
            custom_rgba: [0, 0, 0, 255],
            outlines: true,
            outline_thickness: 1.0,
            outline_opacity: 0.5,
            center_dot: false,
            center_dot_thickness: 2.0,
            center_dot_opacity: 1.0,
            fade_on_firing_error: true,
            override_firing_error_offset: false,
            show_spectated: true,
            inner: CrosshairLineGroup::inner_default(),
            outer: CrosshairLineGroup::outer_default(),
        }
    }
}

impl ReticleStyle {
    #[must_use]
    pub fn resolved_rgb(&self) -> [u8; 3] {
        if self.color == CrosshairColorPreset::Custom {
            [self.custom_rgba[0], self.custom_rgba[1], self.custom_rgba[2]]
        } else {
            self.color.rgb()
        }
    }
}

/// Sniper scope (`S`) reticle definition.
#[derive(Debug, Clone, PartialEq)]
pub struct SniperScopeStyle {
    pub color: CrosshairColorPreset,
    pub custom_rgba: [u8; 4],
    pub center_dot: bool,
    pub center_dot_thickness: f32,
    pub center_dot_opacity: f32,
    pub scale: f32,
    pub outlines: bool,
    pub outline_thickness: f32,
    pub outline_opacity: f32,
}

impl Default for SniperScopeStyle {
    fn default() -> Self {
        Self {
            color: CrosshairColorPreset::Red,
            custom_rgba: [255, 0, 0, 255],
            center_dot: true,
            center_dot_thickness: 1.0,
            center_dot_opacity: 1.0,
            scale: 1.0,
            outlines: true,
            outline_thickness: 1.0,
            outline_opacity: 0.5,
        }
    }
}

impl SniperScopeStyle {
    #[must_use]
    pub fn resolved_rgb(&self) -> [u8; 3] {
        if self.color == CrosshairColorPreset::Custom {
            [self.custom_rgba[0], self.custom_rgba[1], self.custom_rgba[2]]
        } else {
            self.color.rgb()
        }
    }
}

/// Complete decoded VALORANT crosshair profile supporting `P`, `A`, and `S` sections.
#[derive(Debug, Clone, PartialEq)]
pub struct ValorantCrosshair {
    pub use_advanced_options: bool,
    pub use_primary_for_ads: bool,
    pub primary: ReticleStyle,
    pub ads: ReticleStyle,
    pub sniper: SniperScopeStyle,
}

impl Default for ValorantCrosshair {
    fn default() -> Self {
        Self {
            use_advanced_options: false,
            use_primary_for_ads: true,
            primary: ReticleStyle::default(),
            ads: ReticleStyle::default(),
            sniper: SniperScopeStyle::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Global,
    Primary,
    Ads,
    Sniper,
}

fn parse_bool(key: &str, val: &str) -> Result<bool, CrosshairParseError> {
    match val {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(CrosshairParseError::InvalidBool {
            key: key.to_owned(),
            value: val.to_owned(),
        }),
    }
}

fn parse_f32(key: &str, val: &str) -> Result<f32, CrosshairParseError> {
    let parsed = val
        .parse::<f32>()
        .map_err(|_| CrosshairParseError::InvalidNumber {
            key: key.to_owned(),
            value: val.to_owned(),
        })?;
    if !parsed.is_finite() {
        return Err(CrosshairParseError::InvalidNumber {
            key: key.to_owned(),
            value: val.to_owned(),
        });
    }
    Ok(parsed)
}

fn parse_u8(key: &str, val: &str) -> Result<u8, CrosshairParseError> {
    val.parse::<u8>()
        .map_err(|_| CrosshairParseError::InvalidNumber {
            key: key.to_owned(),
            value: val.to_owned(),
        })
}

fn parse_hex_rgba(hex: &str) -> Result<[u8; 4], CrosshairParseError> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 && clean.len() != 8 {
        return Err(CrosshairParseError::InvalidCustomHex(hex.to_owned()));
    }
    let r = u8::from_str_radix(&clean[0..2], 16)
        .map_err(|_| CrosshairParseError::InvalidCustomHex(hex.to_owned()))?;
    let g = u8::from_str_radix(&clean[2..4], 16)
        .map_err(|_| CrosshairParseError::InvalidCustomHex(hex.to_owned()))?;
    let b = u8::from_str_radix(&clean[4..6], 16)
        .map_err(|_| CrosshairParseError::InvalidCustomHex(hex.to_owned()))?;
    let a = if clean.len() == 8 {
        u8::from_str_radix(&clean[6..8], 16)
            .map_err(|_| CrosshairParseError::InvalidCustomHex(hex.to_owned()))?
    } else {
        255
    };
    Ok([r, g, b, a])
}

fn format_float(v: f32) -> String {
    let rounded = (v * 1000.0).round() / 1000.0;
    let mut s = format!("{rounded:.3}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        "0".to_owned()
    } else {
        s
    }
}

fn format_hex_rgba(rgba: [u8; 4]) -> String {
    format!("{:02X}{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2], rgba[3])
}

impl ValorantCrosshair {
    /// Parses a VALORANT crosshair profile string into structured settings,
    /// populating exact implicit defaults for every omitted key.
    pub fn from_code(code: &str) -> Result<Self, CrosshairParseError> {
        let trimmed = code.trim();
        if trimmed.is_empty() {
            return Err(CrosshairParseError::Empty);
        }

        let tokens: Vec<&str> = trimmed.split(';').filter(|t| !t.is_empty()).collect();
        let Some(&version) = tokens.first() else {
            return Err(CrosshairParseError::Empty);
        };
        if version != "0" {
            return Err(CrosshairParseError::UnsupportedVersion(version.to_owned()));
        }

        let mut profile = Self::default();
        let mut section = Section::Global;
        let mut idx = 1usize;

        while idx < tokens.len() {
            let token = tokens[idx];
            match token {
                "P" => {
                    section = Section::Primary;
                    idx += 1;
                    continue;
                }
                "A" => {
                    section = Section::Ads;
                    idx += 1;
                    continue;
                }
                "S" if section == Section::Global
                    || idx + 1 >= tokens.len()
                    || matches!(
                        tokens.get(idx + 1).copied(),
                        Some("c" | "u" | "d" | "z" | "a" | "s" | "h" | "t" | "o")
                    ) =>
                {
                    // Capital `S` switches to the Sniper Scope section.
                    // (Note: inside `S`, lowercase `s` is sniper scale.)
                    section = Section::Sniper;
                    idx += 1;
                    continue;
                }
                _ => {}
            }

            let Some(&val) = tokens.get(idx + 1) else {
                return Err(CrosshairParseError::MissingValue(token.to_owned()));
            };
            idx += 2;

            match section {
                Section::Global => match token {
                    "s" => profile.use_advanced_options = parse_bool(token, val)?,
                    "p" => profile.use_primary_for_ads = parse_bool(token, val)?,
                    "c" | "u" | "h" | "t" | "o" | "d" | "z" | "a" | "f" | "m" => {
                        apply_reticle_kv(&mut profile.primary, token, val)?;
                    }
                    _ => {}
                },
                Section::Primary => {
                    if token == "p" {
                        profile.use_primary_for_ads = parse_bool(token, val)?;
                    } else {
                        apply_reticle_kv(&mut profile.primary, token, val)?;
                    }
                }
                Section::Ads => {
                    apply_reticle_kv(&mut profile.ads, token, val)?;
                }
                Section::Sniper => {
                    apply_sniper_kv(&mut profile.sniper, token, val)?;
                }
            }
        }

        if !profile.use_advanced_options && profile.use_primary_for_ads {
            profile.ads = profile.primary.clone();
        }

        Ok(profile)
    }

    /// Serializes the crosshair back into a compact VALORANT share code,
    /// omitting keys that equal VALORANT's implicit defaults.
    #[must_use]
    pub fn to_code(&self) -> String {
        let mut out = String::from("0");
        if self.use_advanced_options {
            out.push_str(";s;1");
        }
        if !self.use_primary_for_ads {
            out.push_str(";p;0");
        }

        let mut primary_part = String::new();
        serialize_reticle(&self.primary, &ReticleStyle::default(), &mut primary_part);
        out.push_str(";P");
        out.push_str(&primary_part);

        if self.use_advanced_options || self.ads != self.primary {
            let mut ads_part = String::new();
            serialize_reticle(&self.ads, &ReticleStyle::default(), &mut ads_part);
            if !ads_part.is_empty() || self.ads != ReticleStyle::default() {
                out.push_str(";A");
                out.push_str(&ads_part);
            }
        }

        let mut sniper_part = String::new();
        serialize_sniper(&self.sniper, &SniperScopeStyle::default(), &mut sniper_part);
        if !sniper_part.is_empty() {
            out.push_str(";S");
            out.push_str(&sniper_part);
        }

        out
    }

    /// Resolves the active reticle for hipfire vs ADS.
    #[must_use]
    pub fn active_reticle(&self, is_ads: bool) -> &ReticleStyle {
        if is_ads && (self.use_advanced_options || !self.use_primary_for_ads) {
            &self.ads
        } else {
            &self.primary
        }
    }
}

fn apply_reticle_kv(
    style: &mut ReticleStyle,
    key: &str,
    val: &str,
) -> Result<(), CrosshairParseError> {
    match key {
        "c" => style.color = CrosshairColorPreset::from_u8(parse_u8(key, val)?)?,
        "u" => style.custom_rgba = parse_hex_rgba(val)?,
        "h" => style.outlines = parse_bool(key, val)?,
        "t" => style.outline_thickness = parse_f32(key, val)?.clamp(1.0, 6.0),
        "o" => style.outline_opacity = parse_f32(key, val)?.clamp(0.0, 1.0),
        "d" => style.center_dot = parse_bool(key, val)?,
        "z" => style.center_dot_thickness = parse_f32(key, val)?.clamp(1.0, 10.0),
        "a" => style.center_dot_opacity = parse_f32(key, val)?.clamp(0.0, 1.0),
        "f" => style.fade_on_firing_error = parse_bool(key, val)?,
        "m" => style.override_firing_error_offset = parse_bool(key, val)?,
        "s" => style.show_spectated = parse_bool(key, val)?,
        "0b" => style.inner.show = parse_bool(key, val)?,
        "0t" => style.inner.thickness = parse_f32(key, val)?.clamp(0.0, 10.0),
        "0l" => style.inner.length = parse_f32(key, val)?.clamp(0.0, 20.0),
        "0v" => style.inner.vertical_length = Some(parse_f32(key, val)?.clamp(0.0, 20.0)),
        "0g" => {
            if !parse_bool(key, val)? && style.inner.vertical_length.is_none() {
                style.inner.vertical_length = Some(style.inner.length);
            }
        }
        "0o" => style.inner.offset = parse_f32(key, val)?.clamp(0.0, 20.0),
        "0a" => style.inner.opacity = parse_f32(key, val)?.clamp(0.0, 1.0),
        "0m" => style.inner.movement_error = parse_bool(key, val)?,
        "0f" => style.inner.firing_error = parse_bool(key, val)?,
        "0s" => style.inner.movement_error_scale = parse_f32(key, val)?.clamp(0.0, 5.0),
        "0e" => style.inner.firing_error_scale = parse_f32(key, val)?.clamp(0.0, 5.0),
        "1b" => style.outer.show = parse_bool(key, val)?,
        "1t" => style.outer.thickness = parse_f32(key, val)?.clamp(0.0, 10.0),
        "1l" => style.outer.length = parse_f32(key, val)?.clamp(0.0, 20.0),
        "1v" => style.outer.vertical_length = Some(parse_f32(key, val)?.clamp(0.0, 20.0)),
        "1g" => {
            if !parse_bool(key, val)? && style.outer.vertical_length.is_none() {
                style.outer.vertical_length = Some(style.outer.length);
            }
        }
        "1o" => style.outer.offset = parse_f32(key, val)?.clamp(0.0, 20.0),
        "1a" => style.outer.opacity = parse_f32(key, val)?.clamp(0.0, 1.0),
        "1m" => style.outer.movement_error = parse_bool(key, val)?,
        "1f" => style.outer.firing_error = parse_bool(key, val)?,
        "1s" => style.outer.movement_error_scale = parse_f32(key, val)?.clamp(0.0, 5.0),
        "1e" => style.outer.firing_error_scale = parse_f32(key, val)?.clamp(0.0, 5.0),
        _ => {}
    }
    Ok(())
}

fn apply_sniper_kv(
    style: &mut SniperScopeStyle,
    key: &str,
    val: &str,
) -> Result<(), CrosshairParseError> {
    match key {
        "c" => style.color = CrosshairColorPreset::from_u8(parse_u8(key, val)?)?,
        "u" => style.custom_rgba = parse_hex_rgba(val)?,
        "d" => style.center_dot = parse_bool(key, val)?,
        "z" => style.center_dot_thickness = parse_f32(key, val)?.clamp(1.0, 10.0),
        "a" => style.center_dot_opacity = parse_f32(key, val)?.clamp(0.0, 1.0),
        "s" => style.scale = parse_f32(key, val)?.clamp(0.5, 4.0),
        "h" => style.outlines = parse_bool(key, val)?,
        "t" => style.outline_thickness = parse_f32(key, val)?.clamp(1.0, 6.0),
        "o" => style.outline_opacity = parse_f32(key, val)?.clamp(0.0, 1.0),
        _ => {}
    }
    Ok(())
}

fn push_bool(buf: &mut String, key: &str, value: bool, default: bool) {
    if value != default {
        let _ = write!(buf, ";{key};{}", u8::from(value));
    }
}

fn push_f32(buf: &mut String, key: &str, value: f32, default: f32) {
    if (value - default).abs() > 1e-4 {
        let _ = write!(buf, ";{key};{}", format_float(value));
    }
}

fn serialize_line_group(
    prefix: char,
    group: &CrosshairLineGroup,
    def: &CrosshairLineGroup,
    out: &mut String,
) {
    if group.show != def.show {
        let _ = write!(out, ";{prefix}b;{}", u8::from(group.show));
    }
    if (group.thickness - def.thickness).abs() > 1e-4 {
        let _ = write!(out, ";{prefix}t;{}", format_float(group.thickness));
    }
    if (group.length - def.length).abs() > 1e-4 {
        let _ = write!(out, ";{prefix}l;{}", format_float(group.length));
    }
    if let Some(v) = group.vertical_length {
        let _ = write!(out, ";{prefix}v;{}", format_float(v));
    }
    if (group.offset - def.offset).abs() > 1e-4 {
        let _ = write!(out, ";{prefix}o;{}", format_float(group.offset));
    }
    if (group.opacity - def.opacity).abs() > 1e-4 {
        let _ = write!(out, ";{prefix}a;{}", format_float(group.opacity));
    }
    if group.movement_error != def.movement_error {
        let _ = write!(out, ";{prefix}m;{}", u8::from(group.movement_error));
    }
    if group.firing_error != def.firing_error {
        let _ = write!(out, ";{prefix}f;{}", u8::from(group.firing_error));
    }
    if (group.movement_error_scale - def.movement_error_scale).abs() > 1e-4 {
        let _ = write!(
            out,
            ";{prefix}s;{}",
            format_float(group.movement_error_scale)
        );
    }
    if (group.firing_error_scale - def.firing_error_scale).abs() > 1e-4 {
        let _ = write!(out, ";{prefix}e;{}", format_float(group.firing_error_scale));
    }
}

fn serialize_reticle(style: &ReticleStyle, def: &ReticleStyle, out: &mut String) {
    if style.color != def.color {
        let _ = write!(out, ";c;{}", style.color.to_u8());
    }
    if style.color == CrosshairColorPreset::Custom && style.custom_rgba != def.custom_rgba {
        let _ = write!(out, ";u;{}", format_hex_rgba(style.custom_rgba));
    }
    push_bool(out, "h", style.outlines, def.outlines);
    push_f32(out, "t", style.outline_thickness, def.outline_thickness);
    push_f32(out, "o", style.outline_opacity, def.outline_opacity);
    push_bool(out, "d", style.center_dot, def.center_dot);
    push_f32(
        out,
        "z",
        style.center_dot_thickness,
        def.center_dot_thickness,
    );
    push_f32(out, "a", style.center_dot_opacity, def.center_dot_opacity);
    push_bool(
        out,
        "f",
        style.fade_on_firing_error,
        def.fade_on_firing_error,
    );
    push_bool(
        out,
        "m",
        style.override_firing_error_offset,
        def.override_firing_error_offset,
    );
    push_bool(out, "s", style.show_spectated, def.show_spectated);
    serialize_line_group('0', &style.inner, &def.inner, out);
    serialize_line_group('1', &style.outer, &def.outer, out);
}

fn serialize_sniper(style: &SniperScopeStyle, def: &SniperScopeStyle, out: &mut String) {
    if style.color != def.color {
        let _ = write!(out, ";c;{}", style.color.to_u8());
    }
    if style.color == CrosshairColorPreset::Custom && style.custom_rgba != def.custom_rgba {
        let _ = write!(out, ";u;{}", format_hex_rgba(style.custom_rgba));
    }
    push_bool(out, "d", style.center_dot, def.center_dot);
    push_f32(
        out,
        "z",
        style.center_dot_thickness,
        def.center_dot_thickness,
    );
    push_f32(out, "a", style.center_dot_opacity, def.center_dot_opacity);
    push_f32(out, "s", style.scale, def.scale);
    push_bool(out, "h", style.outlines, def.outlines);
    push_f32(out, "t", style.outline_thickness, def.outline_thickness);
    push_f32(out, "o", style.outline_opacity, def.outline_opacity);
}

/// Live weapon/movement state passed into the crosshair renderer every frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrosshairErrorState {
    pub movement_error_deg: f32,
    pub firing_error_deg: f32,
    pub is_ads: bool,
    pub is_sniper_scoped: bool,
    pub scope_alpha: f32,
    pub pixels_per_degree: f32,
}

struct DrawCtx<'a> {
    painter: &'a Painter,
    cx_px: f32,
    cy_px: f32,
    inv_ppp: f32,
    rgb: [u8; 3],
    outline: Option<(f32, Color32)>,
}

fn draw_pixel_rect(
    painter: &Painter,
    rect_px: [f32; 4],
    inv_ppp: f32,
    fill: Color32,
    outline: Option<(f32, Color32)>,
) {
    let [x_px, y_px, w_px, h_px] = rect_px;
    if w_px <= 0.0 || h_px <= 0.0 {
        return;
    }
    let rx = x_px.round();
    let ry = y_px.round();
    let rw = w_px.round().max(1.0);
    let rh = h_px.round().max(1.0);

    if let Some((ot_px, ocol)) = outline {
        let ot = ot_px.round().max(1.0);
        let orect = Rect::from_min_max(
            Pos2::new((rx - ot) * inv_ppp, (ry - ot) * inv_ppp),
            Pos2::new((rx + rw + ot) * inv_ppp, (ry + rh + ot) * inv_ppp),
        );
        painter.rect_filled(orect, 0.0, ocol);
    }

    let rect = Rect::from_min_max(
        Pos2::new(rx * inv_ppp, ry * inv_ppp),
        Pos2::new((rx + rw) * inv_ppp, (ry + rh) * inv_ppp),
    );
    painter.rect_filled(rect, 0.0, fill);
}

/// Renders the VALORANT crosshair aligned to exact integer physical screen pixels.
pub fn render_crosshair(
    painter: &Painter,
    screen_rect: Rect,
    pixels_per_point: f32,
    profile: &ValorantCrosshair,
    error: CrosshairErrorState,
) {
    let ppp = pixels_per_point.max(0.5);
    let inv_ppp = 1.0 / ppp;
    let cx_px = (screen_rect.center().x * ppp).round();
    let cy_px = (screen_rect.center().y * ppp).round();

    let effective_scope_alpha = if error.is_sniper_scoped && error.scope_alpha <= 0.0 {
        1.0
    } else {
        error.scope_alpha.clamp(0.0, 1.0)
    };
    if effective_scope_alpha > 0.01 {
        render_sniper_scope(
            painter,
            screen_rect,
            cx_px,
            cy_px,
            inv_ppp,
            &profile.sniper,
            effective_scope_alpha,
        );
        if error.is_sniper_scoped {
            return;
        }
    }

    let style = profile.active_reticle(error.is_ads);
    let [r, g, b] = style.resolved_rgb();
    let ppd = error.pixels_per_degree.max(8.0);
    let outline_alpha = (style.outline_opacity * 255.0).round().clamp(0.0, 255.0) as u8;
    let outline_cfg = style
        .outlines
        .then_some((style.outline_thickness, Color32::from_rgba_unmultiplied(0, 0, 0, outline_alpha)));

    let fade_alpha_scale = if style.fade_on_firing_error {
        (1.0 - (error.firing_error_deg * 0.35)).clamp(0.15, 1.0)
    } else {
        1.0
    };

    let ctx = DrawCtx {
        painter,
        cx_px,
        cy_px,
        inv_ppp,
        rgb: [r, g, b],
        outline: outline_cfg,
    };

    if style.outer.show && style.outer.thickness > 0.0 {
        draw_line_group(&ctx, &style.outer, error, ppd, fade_alpha_scale);
    }

    if style.inner.show && style.inner.thickness > 0.0 {
        draw_line_group(&ctx, &style.inner, error, ppd, fade_alpha_scale);
    }

    if style.center_dot && style.center_dot_thickness > 0.0 {
        let dot_size = style.center_dot_thickness.round().max(1.0);
        let half = (dot_size * 0.5).floor();
        let alpha = (style.center_dot_opacity * 255.0).round().clamp(0.0, 255.0) as u8;
        draw_pixel_rect(
            painter,
            [cx_px - half, cy_px - half, dot_size, dot_size],
            inv_ppp,
            Color32::from_rgba_unmultiplied(r, g, b, alpha),
            outline_cfg,
        );
    }
}

fn draw_line_group(
    ctx: &DrawCtx<'_>,
    group: &CrosshairLineGroup,
    error: CrosshairErrorState,
    ppd: f32,
    fade_alpha_scale: f32,
) {
    let move_px = if group.movement_error {
        error.movement_error_deg * group.movement_error_scale * ppd * 0.55
    } else {
        0.0
    };
    let fire_px = if group.firing_error {
        error.firing_error_deg * group.firing_error_scale * ppd * 0.55
    } else {
        0.0
    };

    let gap = (group.offset + move_px + fire_px).round();
    let thick = group.thickness.round().max(1.0);
    let half_t = (thick * 0.5).floor();
    let h_len = group.length.round();
    let v_len = group.vertical_length.unwrap_or(group.length).round();
    let alpha = (group.opacity * fade_alpha_scale * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8;
    let fill = Color32::from_rgba_unmultiplied(ctx.rgb[0], ctx.rgb[1], ctx.rgb[2], alpha);

    // Left arm
    draw_pixel_rect(
        ctx.painter,
        [ctx.cx_px - gap - h_len, ctx.cy_px - half_t, h_len, thick],
        ctx.inv_ppp,
        fill,
        ctx.outline,
    );
    // Right arm
    draw_pixel_rect(
        ctx.painter,
        [
            ctx.cx_px + gap + (thick - half_t * 2.0),
            ctx.cy_px - half_t,
            h_len,
            thick,
        ],
        ctx.inv_ppp,
        fill,
        ctx.outline,
    );
    // Top arm
    draw_pixel_rect(
        ctx.painter,
        [ctx.cx_px - half_t, ctx.cy_px - gap - v_len, thick, v_len],
        ctx.inv_ppp,
        fill,
        ctx.outline,
    );
    // Bottom arm
    draw_pixel_rect(
        ctx.painter,
        [
            ctx.cx_px - half_t,
            ctx.cy_px + gap + (thick - half_t * 2.0),
            thick,
            v_len,
        ],
        ctx.inv_ppp,
        fill,
        ctx.outline,
    );
}

fn render_sniper_scope(
    painter: &Painter,
    screen_rect: Rect,
    cx_px: f32,
    cy_px: f32,
    inv_ppp: f32,
    sniper: &SniperScopeStyle,
    alpha_scale: f32,
) {
    let a = alpha_scale.clamp(0.0, 1.0);
    let center = Pos2::new(cx_px * inv_ppp, cy_px * inv_ppp);
    let scope_radius = screen_rect.height() * 0.44;
    let black = Color32::from_rgba_unmultiplied(5, 7, 10, (255.0 * a).round() as u8);

    // Outer vignette frame covering outside the circular scope aperture.
    let top_rect = Rect::from_min_max(
        screen_rect.min,
        Pos2::new(screen_rect.max.x, (center.y - scope_radius).max(screen_rect.min.y)),
    );
    let bot_rect = Rect::from_min_max(
        Pos2::new(screen_rect.min.x, (center.y + scope_radius).min(screen_rect.max.y)),
        screen_rect.max,
    );
    let left_rect = Rect::from_min_max(
        Pos2::new(screen_rect.min.x, center.y - scope_radius),
        Pos2::new((center.x - scope_radius).max(screen_rect.min.x), center.y + scope_radius),
    );
    let right_rect = Rect::from_min_max(
        Pos2::new((center.x + scope_radius).min(screen_rect.max.x), center.y - scope_radius),
        Pos2::new(screen_rect.max.x, center.y + scope_radius),
    );
    for r in [top_rect, bot_rect, left_rect, right_rect] {
        if r.is_positive() {
            painter.rect_filled(r, 0.0, black);
        }
    }
    painter.circle_stroke(center, scope_radius * 1.18, Stroke::new(scope_radius * 0.36, black));

    // Precision stadia lines aligned to exact pixel center.
    let line_col = Color32::from_rgba_unmultiplied(15, 20, 25, (210.0 * a).round() as u8);
    draw_pixel_rect(
        painter,
        [
            cx_px - (scope_radius / inv_ppp),
            cy_px,
            (scope_radius * 2.0) / inv_ppp,
            1.0,
        ],
        inv_ppp,
        line_col,
        None,
    );
    draw_pixel_rect(
        painter,
        [
            cx_px,
            cy_px - (scope_radius / inv_ppp),
            1.0,
            (scope_radius * 2.0) / inv_ppp,
        ],
        inv_ppp,
        line_col,
        None,
    );

    if sniper.center_dot && sniper.center_dot_thickness > 0.0 {
        let dot_size = (sniper.center_dot_thickness * sniper.scale).round().max(1.0);
        let half = (dot_size * 0.5).floor();
        let [r, g, b] = sniper.resolved_rgb();
        let alpha = (sniper.center_dot_opacity * a * 255.0).round().clamp(0.0, 255.0) as u8;
        let o_alpha = (sniper.outline_opacity * a * 255.0).round().clamp(0.0, 255.0) as u8;
        let outline = sniper
            .outlines
            .then_some((sniper.outline_thickness, Color32::from_rgba_unmultiplied(0, 0, 0, o_alpha)));
        draw_pixel_rect(
            painter,
            [cx_px - half, cy_px - half, dot_size, dot_size],
            inv_ppp,
            Color32::from_rgba_unmultiplied(r, g, b, alpha),
            outline,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crosshair_round_trip_matches_identically_with_implicit_defaults() {
        let samples = [
            "0;P;c;3;h;0;f;0;0t;1;0l;4;0o;1;0a;1;0f;0;1t;1;1o;0;1a;0.567",
            "0;P;c;5;h;0;0l;4;0o;2;0a;1;0f;0;1b;0",
            "0;s;1;P;c;8;u;FF33AAFF;d;1;z;2;0b;0;1b;0;A;c;1;0t;1;0l;3;0o;2;S;c;5;s;1.25;o;1",
            "0;P",
        ];

        for sample in samples {
            let parsed = ValorantCrosshair::from_code(sample)
                .unwrap_or_else(|e| panic!("failed parsing '{sample}': {e}"));
            let serialized = parsed.to_code();
            let reparsed = ValorantCrosshair::from_code(&serialized)
                .unwrap_or_else(|e| panic!("failed reparsing '{serialized}': {e}"));
            assert_eq!(parsed, reparsed, "round-trip mismatch for '{sample}'");
        }
    }

    #[test]
    fn omitted_keys_populate_exact_implicit_defaults() {
        let parsed = ValorantCrosshair::from_code("0;P;c;3;h;0;f;0;0t;1;0l;4;0o;1;0a;1;0f;0;1t;1;1o;0;1a;0.567")
            .expect("valid sample code");

        assert_eq!(parsed.primary.color, CrosshairColorPreset::GreenYellow);
        assert!(!parsed.primary.outlines);
        assert!(!parsed.primary.fade_on_firing_error);
        assert!(parsed.primary.inner.show); // Omitted `0b` defaults to true
        assert!(!parsed.primary.inner.movement_error); // Omitted `0m` defaults to false
        assert!(parsed.primary.outer.show); // Omitted `1b` defaults to true
        assert_eq!(parsed.primary.outer.length, 2.0); // Omitted `1l` defaults to 2
        assert_eq!(parsed.primary.outline_thickness, 1.0); // Omitted `t` defaults to 1
    }

    #[test]
    fn invalid_crosshair_codes_return_typed_errors_without_panic() {
        assert_eq!(ValorantCrosshair::from_code(""), Err(CrosshairParseError::Empty));
        assert!(matches!(
            ValorantCrosshair::from_code("1;P;c;1"),
            Err(CrosshairParseError::UnsupportedVersion(_))
        ));
        assert!(matches!(
            ValorantCrosshair::from_code("0;P;c;99"),
            Err(CrosshairParseError::InvalidColorPreset(99))
        ));
        assert!(matches!(
            ValorantCrosshair::from_code("0;P;0t"),
            Err(CrosshairParseError::MissingValue(_))
        ));
        assert!(matches!(
            ValorantCrosshair::from_code("0;P;c;8;u;ZZZZZZ"),
            Err(CrosshairParseError::InvalidCustomHex(_))
        ));
    }
}
