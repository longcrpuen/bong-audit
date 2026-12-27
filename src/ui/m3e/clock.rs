use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use bong::config::{AppLanguage, ClockStyle};
use bong::db::{local_now, LocalDateTime};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::fonts::{
    font_alarm_hours, font_alarm_minutes, font_alarm_wide_hours, font_alarm_wide_minutes,
    font_display_black_round, font_display_light, font_display_round, font_display_slant_bold,
    font_display_tall_thin, font_display_wide,
};

use super::art_geometry::{
    arc, radial_wave, rotate, rounded_rect, sample_path,
    PathSegment::{Cubic, Line},
    Polygon,
};
use super::bento::BentoSurfaceRole;
use super::color::{contrast_ratio, M3ePalette};
use super::shell::font_semibold;

pub(super) const LANDSCAPE_ASPECT_THRESHOLD: f32 = 1.35;

/// 4 responsive layout tiers for `ClockStyle::CondensedSplit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CondensedSplitTier {
    CompactPicker,
    Standard,
    WideLandscape,
    LargeHero,
}

pub(super) fn condensed_split_tier(bounds: Rect) -> CondensedSplitTier {
    let min_dim = bounds.width().min(bounds.height());
    if min_dim < 120.0 {
        CondensedSplitTier::CompactPicker
    } else if layout_aspect(bounds) >= LANDSCAPE_ASPECT_THRESHOLD {
        CondensedSplitTier::WideLandscape
    } else if min_dim >= 340.0 {
        CondensedSplitTier::LargeHero
    } else {
        CondensedSplitTier::Standard
    }
}

pub(super) const STYLES: [ClockStyle; 8] = [
    ClockStyle::Pixel2x2,
    ClockStyle::TiltedPill,
    ClockStyle::CondensedSplit,
    ClockStyle::LeafCookie12,
    ClockStyle::KineticWedge,
    ClockStyle::OrbitalBead,
    ClockStyle::ChronoEq,
    ClockStyle::DualChamber,
];

pub(super) fn label(style: ClockStyle) -> &'static str {
    match style {
        ClockStyle::Pixel2x2 => "Pixel 2×2",
        ClockStyle::TiltedPill => "Tilted Pill",
        ClockStyle::CondensedSplit => "Condensed Split",
        ClockStyle::LeafCookie12 => "Leaf Cookie 12",
        ClockStyle::KineticWedge => "Kinetic Wedge",
        ClockStyle::OrbitalBead => "Orbital Bead",
        ClockStyle::ChronoEq => "Chrono EQ",
        ClockStyle::DualChamber => "Dual Chamber",
    }
}

pub(super) const fn is_frameless(style: ClockStyle) -> bool {
    matches!(
        style,
        ClockStyle::TiltedPill
            | ClockStyle::LeafCookie12
            | ClockStyle::KineticWedge
            | ClockStyle::OrbitalBead
    )
}

#[inline]
pub(super) fn layout_aspect(bounds: Rect) -> f32 {
    bounds.width() / bounds.height().max(1.0)
}

pub(super) fn is_landscape_layout(aspect: f32) -> bool {
    aspect >= LANDSCAPE_ASPECT_THRESHOLD
}

#[derive(Clone, Copy)]
pub(super) struct CardChromeInks {
    pub(super) date_fg: Color32,
    pub(super) date_pill_bg: Option<Color32>,
    pub(super) greeting_fg: Color32,
    pub(super) greeting_pill_bg: Option<Color32>,
}

#[derive(Clone, Copy)]
pub(super) struct ClockTime {
    date_time: LocalDateTime,
    fraction: Duration,
}

impl ClockTime {
    pub(super) fn now() -> Self {
        let utc = || SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
        let before = utc();
        let date_time = local_now();
        let after = utc();
        Self {
            date_time: if before.as_secs() == after.as_secs() {
                date_time
            } else {
                local_now()
            },
            fraction: Duration::from_nanos(u64::from(after.subsec_nanos())),
        }
    }

    pub(super) fn date_time(self) -> LocalDateTime {
        self.date_time
    }

    pub(super) fn next_repaint(self, style: ClockStyle) -> Duration {
        let seconds = match style {
            ClockStyle::Pixel2x2 | ClockStyle::TiltedPill | ClockStyle::CondensedSplit => {
                60 - u64::from(self.date_time.second.min(59))
            }
            _ => 1,
        };
        Duration::from_secs(seconds).saturating_sub(self.fraction)
    }

    fn date(self, lang: AppLanguage) -> String {
        let days = match lang {
            AppLanguage::En => ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"],
            AppLanguage::Vi => ["CN", "T2", "T3", "T4", "T5", "T6", "T7"],
        };
        format!(
            "{} {:02}",
            days[usize::from(self.date_time.weekday.min(6))],
            self.date_time.day
        )
    }
}

struct Face<'a> {
    painter: &'a Painter,
    rect: Rect,
    scale: f32,
}

impl<'a> Face<'a> {
    fn new(painter: &'a Painter, bounds: Rect, reference: Vec2) -> Self {
        let scale = (bounds.width() / reference.x).min(bounds.height() / reference.y);
        let rect = Rect::from_center_size(bounds.center(), reference * scale);
        Self {
            painter,
            rect,
            scale,
        }
    }

    fn point(&self, p: Pos2) -> Pos2 {
        self.rect.min + p.to_vec2() * self.scale
    }

    fn box_at(&self, center: Pos2, size: Vec2) -> Rect {
        Rect::from_center_size(self.point(center), size * self.scale)
    }

    fn disk(&self, center: Pos2, r: f32, fill: Color32) {
        self.painter
            .circle_filled(self.point(center), r * self.scale, fill);
    }

    fn capsule(&self, a: Pos2, b: Pos2, width: f32, fill: Color32) {
        let a = self.point(a);
        let b = self.point(b);
        let w = width * self.scale;
        let r = w * 0.5;
        let normal = (b - a).rot90().normalized() * r;
        self.painter.add(Shape::convex_polygon(
            vec![a + normal, a - normal, b - normal, b + normal],
            fill,
            Stroke::NONE,
        ));
        self.painter.circle_filled(a, r, fill);
        self.painter.circle_filled(b, r, fill);
    }

    fn polygon(&self, polygon: &Polygon, fill: Color32) {
        self.painter
            .add(Shape::mesh(polygon.mesh(|p| self.point(p), &[], fill)));
    }

    fn text(&self, center: Pos2, size: Vec2, text: String, ink: Color32, display: bool) {
        let face = if display {
            font_display_round
        } else {
            font_semibold
        };
        self.display_text(center, size, text, ink, face);
    }

    /// Distortion-free isotropic text fitter using static `Google Sans Flex` Display axes.
    fn display_text(
        &self,
        center: Pos2,
        size: Vec2,
        text: String,
        ink: Color32,
        face: fn(&egui::Context, f32) -> egui::FontId,
    ) {
        let rect = self.box_at(center, size);
        paint_fitted_text(self.painter, rect, text, ink, face);
    }

    fn colon_dots(&self, center: Pos2, height: f32, tones: [Color32; 2]) {
        let radius = (height * 0.078).max(2.0);
        let offset = vec2(0.0, height * 0.18);
        self.disk(center - offset, radius, tones[0]);
        self.disk(center + offset, radius, tones[1]);
    }

    /// Paints an M3E stylized `:` separator: top 4-point star (`SoftBurst`) + bottom soft dot.
    fn colon_particles(&self, center: Pos2, height: f32, star_fill: Color32, dot_fill: Color32) {
        let star_center = pos2(center.x, center.y - height * 0.24);
        let star_r = (height * 0.13).max(2.5);
        let star = radial_wave(star_center, star_r, star_r * 0.36, 4, 45.0);
        self.polygon(&star, star_fill);
        let dot_center = pos2(center.x, center.y + height * 0.24);
        self.disk(dot_center, (height * 0.115).max(2.2), dot_fill);
    }
}

fn paint_fitted_text(
    painter: &Painter,
    rect: Rect,
    text: String,
    ink: Color32,
    face: fn(&egui::Context, f32) -> egui::FontId,
) {
    paint_aligned_text(painter, rect, text, ink, face, Align2::CENTER_CENTER);
}

fn paint_aligned_text(
    painter: &Painter,
    rect: Rect,
    text: String,
    ink: Color32,
    face: fn(&egui::Context, f32) -> egui::FontId,
    align: Align2,
) {
    if !rect.is_positive() {
        return;
    }
    let ctx = painter.ctx();
    let layout = |px: f32| painter.layout_no_wrap(text.clone(), face(ctx, px.max(6.0)), ink);
    let mut font_size = (rect.height() * 1.05).max(6.0);
    let mut galley = layout(font_size);
    let bounds = optical_bounds(&galley);
    let fit = (rect.width() / bounds.width().max(1.0))
        .min(rect.height() / bounds.height().max(1.0));
    if !(0.94..=1.06).contains(&fit) {
        font_size = (font_size * fit.clamp(0.25, 1.45)).max(6.0);
        galley = layout(font_size);
    }
    let gb = optical_bounds(&galley);
    let pos = align.align_size_within_rect(gb.size(), rect).min - gb.min.to_vec2();
    painter
        .with_clip_rect(rect.expand(0.5).intersect(painter.clip_rect()))
        .galley(pos, galley, ink);
}

fn optical_bounds(galley: &egui::Galley) -> Rect {
    if galley.mesh_bounds.is_positive() {
        galley.mesh_bounds
    } else {
        Rect::from_min_size(Pos2::ZERO, galley.size())
    }
}

fn fit_clock_galley(
    painter: &Painter,
    text: String,
    ink: Color32,
    face: fn(&egui::Context, f32) -> egui::FontId,
    limit: Vec2,
) -> std::sync::Arc<egui::Galley> {
    let layout = |size| painter.layout_no_wrap(text.clone(), face(painter.ctx(), size), ink);
    let mut size = (limit.y * 1.35).max(1.0);
    let mut galley = layout(size);
    let fit = |galley: &egui::Galley| {
        let bounds = optical_bounds(galley);
        (limit.x / bounds.width().max(1.0)).min(limit.y / bounds.height().max(1.0))
    };
    // Measure again after resizing because the rasterized bounds snap to the pixel grid.
    size = (size * fit(&galley)).max(1.0);
    galley = layout(size);
    while fit(&galley) < 1.0 && size > 1.0 {
        size = (size * fit(&galley).min(0.98)).max(1.0);
        galley = layout(size);
    }
    galley
}

fn strong_tone(background: Color32, tone: Color32, alternate: Color32) -> Color32 {
    if contrast_ratio(background, tone) >= 3.0 {
        tone
    } else {
        alternate
    }
}

fn light_and_dark(a: Color32, b: Color32) -> (Color32, Color32) {
    if contrast_ratio(Color32::BLACK, a) >= contrast_ratio(Color32::BLACK, b) {
        (a, b)
    } else {
        (b, a)
    }
}

fn strong_aa(background: Color32, preferred: Color32, fallback: Color32) -> Color32 {
    if contrast_ratio(background, preferred) >= 4.5 {
        preferred
    } else if contrast_ratio(background, fallback) >= 4.5 {
        fallback
    } else if contrast_ratio(background, Color32::WHITE) >= contrast_ratio(background, Color32::BLACK)
    {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// Resolves vibrant M3E Expressive primary tonal container + ink + accent for clock cards.
fn clock_role_colors(
    palette: &M3ePalette,
    _role: BentoSurfaceRole,
    _prefer_accent_container: bool,
) -> (Color32, Color32, Color32) {
    let bg = palette.primary_container;
    let fg = palette.on_primary_container;
    let accent = if contrast_ratio(bg, palette.primary) >= 3.0 {
        palette.primary
    } else if contrast_ratio(bg, palette.on_primary_container) >= 3.0 {
        palette.on_primary_container
    } else {
        fg
    };
    (bg, fg, accent)
}

fn dual_chamber_silhouette() -> &'static Polygon {
    static CHAMBER: OnceLock<Polygon> = OnceLock::new();
    CHAMBER.get_or_init(|| {
        Polygon::new(sample_path(
            [0., 0.],
            &[
                Line([136., 0.]),
                Cubic([114., 42.], [132., 76.], [94., 102.]),
                Cubic([58., 126.], [72., 164.], [46., 188.]),
                Line([0., 188.]),
            ],
        ))
    })
}

fn dual_chamber_tones(palette: &M3ePalette, role: BentoSurfaceRole) -> (Color32, Color32) {
    let (a, b) = match role {
        BentoSurfaceRole::SecondaryContainer | BentoSurfaceRole::TertiaryContainer => {
            if contrast_ratio(palette.primary, palette.primary_container) >= 4.5 {
                (palette.primary, palette.primary_container)
            } else {
                (palette.on_primary_container, palette.primary_container)
            }
        }
        _ => (palette.primary, palette.on_primary),
    };
    light_and_dark(a, b)
}

/// Paints the full-bleed card surface for card-based clocks (`Pixel2x2`, `CondensedSplit`,
/// `ChronoEq`, `DualChamber`) directly into `card_rect` with `card_r`.
/// Frameless clocks paint no outer rectangular box and return high-contrast AA pill inks.
pub(super) fn paint_card_surface(
    painter: &Painter,
    card_rect: Rect,
    card_r: CornerRadius,
    style: ClockStyle,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) -> CardChromeInks {
    match style {
        ClockStyle::TiltedPill
        | ClockStyle::LeafCookie12
        | ClockStyle::KineticWedge
        | ClockStyle::OrbitalBead => {
            let pill_bg = unorm_tint(palette.surface_container_high, 0.88);
            let ink = strong_aa(
                palette.surface_container_high,
                palette.on_surface,
                palette.on_primary_container,
            );
            CardChromeInks {
                date_fg: ink,
                date_pill_bg: Some(pill_bg),
                greeting_fg: ink,
                greeting_pill_bg: Some(pill_bg),
            }
        }
        ClockStyle::Pixel2x2 | ClockStyle::ChronoEq => {
            let (fill, ink) = if style == ClockStyle::ChronoEq {
                (palette.surface_container_high, palette.on_surface)
            } else {
                let (fill, ink, _) = clock_role_colors(palette, role, false);
                (fill, ink)
            };
            painter.rect_filled(card_rect, card_r, fill);
            let pill = mix_rgb(fill, ink, 0.10);
            CardChromeInks {
                date_fg: ink,
                date_pill_bg: Some(pill),
                greeting_fg: ink,
                greeting_pill_bg: None,
            }
        }
        ClockStyle::CondensedSplit => {
            let (fill, ink, _) = clock_role_colors(palette, role, true);
            painter.rect_filled(card_rect, card_r, fill);
            let pill = mix_rgb(fill, ink, 0.10);
            CardChromeInks {
                date_fg: ink,
                date_pill_bg: Some(pill),
                greeting_fg: ink,
                greeting_pill_bg: None,
            }
        }
        ClockStyle::DualChamber => {
            let (light, dark) = dual_chamber_tones(palette, role);
            let radii = [
                f32::from(card_r.nw),
                f32::from(card_r.ne),
                f32::from(card_r.se),
                f32::from(card_r.sw),
            ];
            painter.rect_filled(card_rect, card_r, dark);
            let sx = card_rect.width() / 200.0;
            let sy = card_rect.height() / 188.0;
            let clipped =
                painter.with_clip_rect(card_rect.expand(0.5).intersect(painter.clip_rect()));
            clipped.add(Shape::mesh(dual_chamber_silhouette().mesh(
                |p| pos2(card_rect.left() + p.x * sx, card_rect.top() + p.y * sy),
                &rounded_rect(card_rect, radii),
                light,
            )));
            CardChromeInks {
                date_fg: dark,
                date_pill_bg: Some(unorm_tint(light, 0.90)),
                greeting_fg: light,
                greeting_pill_bg: Some(unorm_tint(dark, 0.86)),
            }
        }
    }
}

fn pixel(
    painter: &Painter,
    bounds: Rect,
    aspect: f32,
    time: LocalDateTime,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (_, ink, accent) = clock_role_colors(palette, role, false);
    let hours = format!("{:02}", time.hour);
    let minutes = format!("{:02}", time.minute);

    if is_landscape_layout(aspect) {
        let face = Face::new(painter, bounds, vec2(328., 116.));
        for (x, value, color) in [(76., hours, ink), (252., minutes, accent)] {
            face.display_text(
                pos2(x, 58.),
                vec2(136., 94.),
                value,
                color,
                font_display_wide,
            );
        }
        face.colon_dots(pos2(164., 58.), 80., [accent; 2]);
    } else {
        let face = Face::new(painter, bounds, vec2(176., 212.));
        for (y, value, color) in [(54., hours, ink), (158., minutes, accent)] {
            for (x, digit) in [46., 130.].into_iter().zip(value.chars()) {
                face.display_text(
                    pos2(x, y),
                    vec2(76., 94.),
                    digit.to_string(),
                    color,
                    font_display_black_round,
                );
            }
        }
    }
}

fn tilted_pill(
    painter: &Painter,
    bounds: Rect,
    aspect: f32,
    hh: String,
    mm: String,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (fill, ink, accent) = clock_role_colors(palette, role, true);
    if is_landscape_layout(aspect) {
        let face = Face::new(painter, bounds, vec2(308., 130.));
        let center = pos2(154., 65.);
        let pill = vec2(284., 106.);
        let tilt = -4.5;
        let boundary = rounded_rect(Rect::from_center_size(center, pill), [pill.y * 0.5; 4])
            .into_iter()
            .map(|p| rotate(p, center, tilt))
            .collect();
        face.polygon(&Polygon::fan(boundary, center), fill);
        face.display_text(
            pos2(88., 66.),
            vec2(106., 70.),
            hh,
            ink,
            font_display_wide,
        );
        face.colon_particles(pos2(154., 65.), 58., accent, unorm_tint(ink, 0.68));
        face.display_text(
            pos2(220., 64.),
            vec2(106., 70.),
            mm,
            accent,
            font_display_slant_bold,
        );
    } else {
        const PILL: Vec2 = vec2(142.0, 200.0);
        const TILT: f32 = -34.0;
        let face = Face::new(painter, bounds, vec2(192., 206.));
        let center = pos2(96.0, 103.0);
        let boundary = rounded_rect(Rect::from_center_size(center, PILL), [PILL.x * 0.5; 4])
            .into_iter()
            .map(|p| rotate(p, center, TILT))
            .collect();
        face.polygon(&Polygon::fan(boundary, center), fill);
        let size = vec2(84.0, 58.0);
        let upper = rotate(center - vec2(0.0, 32.0), center, TILT);
        let lower = rotate(center + vec2(0.0, 32.0), center, TILT);
        face.display_text(upper, size, hh, unorm_tint(ink, 0.80), font_display_black_round);
        face.display_text(lower, size, mm, accent, font_display_slant_bold);
    }
}

fn condensed_split(
    painter: &Painter,
    bounds: Rect,
    aspect: f32,
    time: LocalDateTime,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (_, ink, accent) = clock_role_colors(palette, role, true);
    let hour = (time.hour + 11) % 12 + 1;
    let hours = format!("{hour:02}");
    let minutes = format!("{:02}", time.minute);
    let am_pm = if time.hour < 12 { "AM" } else { "PM" };

    let min_dim = bounds.width().min(bounds.height());
    let wide = aspect >= LANDSCAPE_ASPECT_THRESHOLD && bounds.height() >= 84.0 && bounds.width() >= 100.0;
    type ClockFontFn = fn(&egui::Context, f32) -> egui::FontId;
    let (hour_font, minute_font): (ClockFontFn, ClockFontFn) = if wide {
        (font_alarm_wide_hours, font_alarm_wide_minutes)
    } else {
        (font_alarm_hours, font_alarm_minutes)
    };

    let (pad_x, pad_y, gap_min, gap_max) = if min_dim < 120.0 {
        (bounds.width() * 0.05, bounds.height() * 0.08, 3.0_f32, 8.0_f32)
    } else if wide {
        (
            8.0_f32.max(bounds.width() * 0.04),
            6.0_f32.max(bounds.height() * 0.06),
            8.0_f32,
            14.0_f32,
        )
    } else if min_dim >= 340.0 {
        (
            14.0_f32.max(bounds.width() * 0.06),
            12.0_f32.max(bounds.height() * 0.06),
            10.0_f32,
            16.0_f32,
        )
    } else {
        (
            8.0_f32.max(bounds.width() * 0.05),
            6.0_f32.max(bounds.height() * 0.06),
            10.0_f32,
            14.0_f32,
        )
    };
    let usable_w = (bounds.width() - pad_x * 2.0).max(8.0);
    let usable_h = (bounds.height() - pad_y * 2.0).max(8.0);
    let target_h = if !wide && min_dim >= 340.0 {
        usable_w.min(usable_h)
    } else {
        usable_h
    };
    // Reserve small horizontal headroom so leading-1 optical shift stays inside bounds.
    let cluster_budget_w = (usable_w - 4.0).max(usable_w * 0.92);
    let hours = fit_clock_galley(
        painter,
        hours,
        ink,
        hour_font,
        vec2(cluster_budget_w * 0.58, target_h),
    );
    let hour_bounds = optical_bounds(&hours);
    let span = hour_bounds.height();
    let period_h = (span * 0.20).max(5.0);
    let min_gap = if span >= 20.0 { 3.0 } else { 1.5 };
    let minute_h = (span * 0.74).min((span - period_h - min_gap).max(span * 0.56));
    let mut minutes = fit_clock_galley(
        painter,
        minutes,
        accent,
        minute_font,
        vec2(cluster_budget_w * 0.38, minute_h),
    );
    let period = fit_clock_galley(
        painter,
        am_pm.into(),
        ink,
        font_semibold,
        vec2(cluster_budget_w * 0.38, period_h),
    );
    let mut minute_bounds = optical_bounds(&minutes);
    let period_bounds = optical_bounds(&period);
    let max_min_h = (span - period_bounds.height() - min_gap).max(4.0);
    if minute_bounds.height() > max_min_h {
        minutes = fit_clock_galley(
            painter,
            minutes.text().to_owned(),
            accent,
            minute_font,
            vec2(cluster_budget_w * 0.38, max_min_h),
        );
        minute_bounds = optical_bounds(&minutes);
    }
    let right_w = minute_bounds.width().max(period_bounds.width());
    let gap = (span * 0.09)
        .clamp(gap_min, gap_max)
        .min((cluster_budget_w * 0.12).max(gap_min));
    let max_group_w = usable_w.max(hour_bounds.width() + right_w + 2.0);
    let gap = gap.min((max_group_w - hour_bounds.width() - right_w).max(2.0));
    let group_w = hour_bounds.width() + gap + right_w;
    // The leading 1 reaches left with its flag while most of its ink sits by the stem.
    let optical_shift = if hour >= 10 {
        let available = ((usable_w - group_w) * 0.5).max(0.0);
        (span * 0.06).clamp(2.0, 8.0).min(available)
    } else {
        0.0
    };
    let left = bounds.center().x - group_w * 0.5 + optical_shift;
    let right_center = left + group_w - right_w * 0.5;
    let top = bounds.center().y - span * 0.5;

    painter.galley(
        pos2(left - hour_bounds.left(), top - hour_bounds.top()),
        hours,
        ink,
    );
    painter.galley(
        pos2(
            right_center - minute_bounds.center().x,
            top - minute_bounds.top(),
        ),
        minutes,
        accent,
    );
    painter.galley(
        pos2(
            right_center - period_bounds.center().x,
            top + span - period_bounds.bottom(),
        ),
        period,
        ink,
    );
}

fn angle(fraction: f32) -> f32 {
    TAU * fraction - FRAC_PI_2
}

fn polar(center: Pos2, radius: f32, angle: f32) -> Pos2 {
    center + Vec2::angled(angle) * radius
}

fn analog(
    face: Face<'_>,
    time: ClockTime,
    date: Option<String>,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
    leaf: bool,
) {
    let _ = role;
    let dial_bg = palette.primary_container;
    let tick_ink = strong_aa(dial_bg, palette.on_primary_container, palette.primary);
    let hour_tone = strong_aa(dial_bg, palette.primary, palette.on_primary_container);
    let minute_tone = strong_aa(dial_bg, palette.on_primary_container, palette.primary);
    let second_dot = strong_aa(dial_bg, palette.primary, palette.on_primary_container);

    let center = pos2(100., 100.);
    let now = time.date_time;
    let minute = f32::from(now.minute) + f32::from(now.second) / 60.;
    let hour_angle = angle((f32::from(now.hour % 12) + minute / 60.) / 12.);
    if leaf {
        let leaf_fill = palette.primary;
        let leaf_poly = rounded_rect(
            Rect::from_min_max(pos2(3., 3.), pos2(197., 197.)),
            [96., 96., 96., 18.],
        );
        face.polygon(&Polygon::fan(leaf_poly, center), leaf_fill);
        face.polygon(&radial_wave(center, 78., 5.2, 12, -90.), dial_bg);
        if let Some(date) = date {
            face.text(pos2(100., 161.), vec2(58., 14.), date, tick_ink, false);
        }
    } else {
        face.disk(center, 96., dial_bg);
        let sweep = 75.0_f32.to_radians();
        let wedge = arc(center, 92., hour_angle - sweep * 0.5, sweep, 36).collect();
        face.polygon(&Polygon::sector(wedge, center), unorm_tint(hour_tone, 0.28));
        for y in [20., 180.] {
            face.disk(pos2(100., y), 4.2, tick_ink);
        }
        for x in [20., 180.] {
            face.capsule(pos2(x - 3.5, 100.), pos2(x + 3.5, 100.), 6.2, tick_ink);
        }
    }
    face.capsule(center, polar(center, 40., hour_angle), 17., hour_tone);
    face.capsule(
        center,
        polar(center, if leaf { 50. } else { 60. }, angle(minute / 60.)),
        12.,
        minute_tone,
    );
    face.disk(center, 9., dial_bg);
    face.disk(center, 4.6, second_dot);
    let dot = polar(
        center,
        if leaf { 78. } else { 86. },
        angle(f32::from(now.second) / 60.),
    );
    face.disk(dot, 6.4, dial_bg);
    face.disk(dot, 4.3, second_dot);
}

fn orbital(
    face: Face<'_>,
    time: LocalDateTime,
    hh: String,
    mm: String,
    date: Option<String>,
    palette: &M3ePalette,
) {
    let center = pos2(112., 112.);
    let fraction = (f32::from(time.minute) + f32::from(time.second) / 60.) / 60.;
    let ring = 86.;
    let arc_col = strong_tone(palette.surface, palette.tertiary, palette.primary);
    face.painter.circle_stroke(
        face.point(center),
        ring * face.scale,
        Stroke::new(4.5 * face.scale, palette.outline_variant),
    );
    if fraction > 0.0 {
        let sweep = TAU * fraction;
        let steps = (96. * fraction).ceil().max(4.0) as usize;
        let points = arc(center, ring, angle(0.0), sweep, steps)
            .map(|p| face.point(p))
            .collect();
        face.painter.add(Shape::line(
            points,
            Stroke::new(5.0 * face.scale, arc_col),
        ));
    }
    let hour_y = if date.is_some() { 98. } else { 112. };
    face.display_text(
        pos2(112., hour_y),
        vec2(106., 68.),
        hh,
        palette.on_surface,
        font_display_black_round,
    );
    if let Some(date) = date {
        face.text(
            pos2(112., 152.),
            vec2(88., 22.),
            date,
            palette.on_surface_variant,
            false,
        );
    }
    let bead = polar(center, ring, angle(fraction));
    let bead_fill = palette.secondary_container;
    let bead_ink = palette.on_secondary_container;
    face.disk(bead, 22., bead_fill);
    face.painter.circle_stroke(
        face.point(bead),
        22. * face.scale,
        Stroke::new((1.5 * face.scale).max(0.75), arc_col),
    );
    face.display_text(bead, vec2(34., 22.), mm, bead_ink, font_display_round);
}

fn chrono_ink(background: Color32, preferred: Color32) -> Color32 {
    if contrast_ratio(background, preferred) >= 4.5 {
        preferred
    } else if contrast_ratio(background, Color32::WHITE) >= 4.5 {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

fn chrono_fill(fill: Color32, track: Color32, card: Color32) -> Color32 {
    let separation = |tone| contrast_ratio(tone, track).min(contrast_ratio(tone, card));
    let pole = if separation(Color32::WHITE) >= separation(Color32::BLACK) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    [0.0, 0.15, 0.30, 0.45, 0.60, 0.75, 0.90]
        .into_iter()
        .map(|step| mix_rgb(fill, pole, step))
        .find(|&tone| separation(tone) >= 3.0)
        .unwrap_or(pole)
}

/// Fills the clock bounds with three proportionally sized equalizer rows.
fn chrono_eq(
    painter: &Painter,
    bounds: Rect,
    time: LocalDateTime,
    date: Option<String>,
    palette: &M3ePalette,
) {
    let card_bg = palette.surface_container_high;
    let card_fg = palette.on_surface;
    let pad_x = (bounds.width() * 0.035).clamp(3.0, 10.0);
    let pad_y = (bounds.height() * 0.035).clamp(3.0, 10.0);
    let inner = bounds.shrink2(vec2(pad_x, pad_y));
    if inner.width() < 24.0 || inner.height() < 24.0 {
        return;
    }

    let mut bars_top = inner.top();
    if let Some(date) = date {
        let header_h = (inner.height() * 0.16).clamp(11.0, 22.0);
        let left_rect = Rect::from_min_size(inner.min, vec2(inner.width() * 0.56, header_h));
        let right_rect = Rect::from_min_size(
            pos2(inner.left() + inner.width() * 0.58, inner.top()),
            vec2(inner.width() * 0.42, header_h),
        );
        paint_fitted_text(
            painter,
            left_rect,
            "CHRONO EQ".into(),
            card_fg,
            font_display_round,
        );
        paint_fitted_text(
            painter,
            right_rect,
            date,
            unorm_tint(card_fg, 0.78),
            font_semibold,
        );
        bars_top += header_h + (inner.height() * 0.04).clamp(2.0, 8.0);
    }

    let bars_rect = Rect::from_min_max(pos2(inner.left(), bars_top), inner.max);
    if bars_rect.height() < 15.0 {
        return;
    }

    // Cohesive M3E 60-30-10 tonal ladder using primary_container steps (zero muddy tertiary brown).
    let min_tone = mix_rgb(palette.secondary, palette.primary_container, 0.20);
    let sec_tone = palette.primary_container;
    let sec_fg = if contrast_ratio(palette.on_primary_container, sec_tone) >= 4.5 {
        palette.on_primary_container
    } else if contrast_ratio(palette.on_surface, sec_tone) >= 4.5 {
        palette.on_surface
    } else if contrast_ratio(Color32::WHITE, sec_tone) >= contrast_ratio(Color32::BLACK, sec_tone) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    let rows = [
        (
            time.hour,
            f32::from(time.hour % 24) / 24.0,
            "HR",
            palette.primary,
            palette.on_primary,
        ),
        (
            time.minute,
            f32::from(time.minute) / 60.0,
            "MIN",
            min_tone,
            palette.on_secondary,
        ),
        (
            time.second,
            f32::from(time.second) / 60.0,
            "SEC",
            sec_tone,
            sec_fg,
        ),
    ];

    let row_gap = (bars_rect.height() * 0.065).clamp(3.0, 12.0);
    let bar_h = (bars_rect.height() - row_gap * 2.0) / 3.0;
    let radius = bar_h.min(bars_rect.width()) * 0.5;
    // Stepped tonal recessed track lifted toward card_bg so dark themes never render pitch-black.
    let lifted_lowest = mix_rgb(palette.surface_container_lowest, card_bg, 0.38);
    let track_bg = if contrast_ratio(lifted_lowest, card_bg) >= 1.15 {
        lifted_lowest
    } else if contrast_ratio(palette.surface_container_lowest, card_bg) >= 1.15 {
        mix_rgb(palette.surface_container_lowest, card_bg, 0.15)
    } else {
        mix_rgb(palette.surface_dim, card_bg, 0.25)
    };
    let right_inset = (radius * 0.45).clamp(8.0, 14.0);
    let labeled_w = bars_rect.width() - right_inset - 4.0;
    let unit_col_w = (bars_rect.width() * 0.18)
        .clamp(22.0, 48.0)
        .min(labeled_w * 0.5);
    let meter_max_w = labeled_w - unit_col_w;
    let min_fill_w = (bar_h * 1.15).min(meter_max_w);
    let unit_ink = chrono_ink(track_bg, card_fg);
    let val_pad_x = (bar_h * 0.24).clamp(4.0, 14.0).min(min_fill_w * 0.2);
    let calibration = fit_clock_galley(
        painter,
        "88".into(),
        card_fg,
        font_display_round,
        vec2((min_fill_w - val_pad_x * 2.0).max(8.0), bar_h * 0.64),
    );
    let value_font = &calibration.job.sections[0].format.font_id;

    for (i, (value, fraction, unit, fill, ink)) in rows.into_iter().enumerate() {
        let y = bars_rect.top() + i as f32 * (bar_h + row_gap);
        let track_rect =
            Rect::from_min_size(pos2(bars_rect.left(), y), vec2(bars_rect.width(), bar_h));
        let fill_w = min_fill_w + (meter_max_w - min_fill_w) * fraction.clamp(0.0, 1.0);
        let fill_rect = Rect::from_min_size(track_rect.min, vec2(fill_w, bar_h));

        let fill = chrono_fill(fill, track_bg, card_bg);
        let ink = chrono_ink(fill, ink);
        painter.rect_filled(track_rect, radius, track_bg);
        painter.rect_filled(fill_rect, radius, fill);

        let value_galley = painter.layout_no_wrap(format!("{value:02}"), value_font.clone(), ink);
        let value_bounds = optical_bounds(&value_galley);
        let x = if fill_w <= min_fill_w + 1.5 {
            fill_rect.center().x - value_bounds.center().x
        } else {
            fill_rect.left() + val_pad_x - value_bounds.left()
        };
        painter.galley(
            pos2(x, fill_rect.center().y - value_bounds.center().y),
            value_galley,
            ink,
        );

        let unit_rect = Rect::from_center_size(
            pos2(
                track_rect.right() - right_inset - unit_col_w * 0.5,
                track_rect.center().y,
            ),
            vec2(unit_col_w, bar_h * 0.52),
        );
        paint_fitted_text(painter, unit_rect, unit.into(), unit_ink, font_semibold);
    }
}

#[derive(Debug, Clone, Copy)]
struct DualChamberLayout {
    hours: Rect,
    minutes: Rect,
    seconds: Rect,
    date: Option<Rect>,
}

/// Evaluates the exact `DualChamber` cubic Bézier diagonal divider X coordinate at screen `y`.
fn dual_chamber_wave_x(card: Rect, y: f32) -> f32 {
    if card.height() <= 0.0 || card.width() <= 0.0 {
        return card.center().x;
    }
    let target_y = ((y - card.top()) / card.height()).clamp(0.0, 1.0) * 188.0;
    let cubic = |p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32| -> [f32; 2] {
        let u = 1.0 - t;
        let b0 = u * u * u;
        let b1 = 3.0 * u * u * t;
        let b2 = 3.0 * u * t * t;
        let b3 = t * t * t;
        [
            b0 * p0[0] + b1 * p1[0] + b2 * p2[0] + b3 * p3[0],
            b0 * p0[1] + b1 * p1[1] + b2 * p2[1] + b3 * p3[1],
        ]
    };
    let seg = if target_y <= 102.0 {
        ([136.0, 0.0], [114.0, 42.0], [132.0, 76.0], [94.0, 102.0])
    } else {
        ([94.0, 102.0], [58.0, 126.0], [72.0, 164.0], [46.0, 188.0])
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..14 {
        let mid = (lo + hi) * 0.5;
        let pt = cubic(seg.0, seg.1, seg.2, seg.3, mid);
        if pt[1] < target_y {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let x_norm = cubic(seg.0, seg.1, seg.2, seg.3, (lo + hi) * 0.5)[0] / 200.0;
    card.left() + x_norm * card.width()
}

fn wave_x_min_over_y(card: Rect, y0: f32, y1: f32) -> f32 {
    let mut best = f32::INFINITY;
    for i in 0..=16 {
        let y = egui::lerp(y0..=y1, i as f32 / 16.0);
        best = best.min(dual_chamber_wave_x(card, y));
    }
    best
}

fn wave_x_max_over_y(card: Rect, y0: f32, y1: f32) -> f32 {
    let mut best = f32::NEG_INFINITY;
    for i in 0..=16 {
        let y = egui::lerp(y0..=y1, i as f32 / 16.0);
        best = best.max(dual_chamber_wave_x(card, y));
    }
    best
}

fn dual_chamber_layout(bounds: Rect, card: Rect, has_date: bool) -> DualChamberLayout {
    let clearance = (card.width() * 0.025).clamp(3.0, 10.0);
    let edge_x = (bounds.width() * 0.035).clamp(3.0, 10.0);
    let edge_y = (bounds.height() * 0.03).clamp(2.0, 8.0);
    let left_lim = bounds.left() + edge_x;
    let right_lim = bounds.right() - edge_x;
    let top_lim = bounds.top() + edge_y;
    let bot_lim = bounds.bottom() - edge_y;
    let bh = (bot_lim - top_lim).max(8.0);
    let wide = bounds.width() / bounds.height().max(1.0) >= 1.22;

    let date_h = if has_date {
        (bh * if wide { 0.17 } else { 0.13 }).clamp(12.0, 28.0)
    } else {
        0.0
    };
    let date_gap = if has_date { (bh * 0.03).max(3.0) } else { 0.0 };
    let sec_h = (bh * if wide { 0.20 } else { 0.15 }).clamp(12.0, 30.0);
    let sec_gap = (bh * 0.03).max(3.0);

    let hours_top = top_lim;
    let hours_bot_max = (bot_lim - sec_h - sec_gap).max(hours_top + 4.0);
    let minutes_top_min = (top_lim + date_h + date_gap).min(bot_lim - 4.0);
    let minutes_bot = bot_lim;

    let mut best_area = -1.0_f32;
    let mut best_h_rect = Rect::NOTHING;
    let mut best_m_rect = Rect::NOTHING;
    // Two-digit black-round aspect ratio (~1.35:1) guides maximization of rendered glyph height.
    const DIGIT_ASPECT: f32 = 1.35;

    let frac_candidates: &[f32] = if wide {
        &[0.52, 0.58, 0.64, 0.70, 0.76, 0.82, 0.88, 0.94, 1.0]
    } else {
        &[0.42, 0.48, 0.54, 0.60, 0.66, 0.72, 0.78]
    };
    for &hf in frac_candidates {
        let h_bot = (hours_top + (hours_bot_max - hours_top) * hf).min(hours_bot_max);
        let h_max_r = wave_x_min_over_y(card, hours_top, h_bot) - clearance;
        let hw = (h_max_r - left_lim).max(0.0);
        let hh = (h_bot - hours_top).max(0.0);
        if hw < 8.0 || hh < 8.0 {
            continue;
        }
        for &mf in frac_candidates {
            let m_top = (minutes_bot - (minutes_bot - minutes_top_min) * mf).max(minutes_top_min);
            let m_min_l = wave_x_max_over_y(card, m_top, minutes_bot) + clearance;
            let mw = (right_lim - m_min_l).max(0.0);
            let mh = (minutes_bot - m_top).max(0.0);
            if mw < 8.0 || mh < 8.0 {
                continue;
            }
            let eq_w = hw.min(mw);
            let eq_h = hh.min(mh);
            let font_scale = (eq_w / DIGIT_ASPECT).min(eq_h);
            // Small preference for taller vertical fill when font scale ties.
            let score = font_scale + eq_h * 0.01;
            if score > best_area {
                best_area = score;
                best_h_rect = Rect::from_min_size(pos2(left_lim, hours_top), vec2(eq_w, eq_h));
                best_m_rect =
                    Rect::from_min_size(pos2(right_lim - eq_w, minutes_bot - eq_h), vec2(eq_w, eq_h));
            }
        }
    }

    // Center each box vertically within its safe lane when there is slack.
    if best_h_rect.is_positive() && best_m_rect.is_positive() {
        let h_slack = ((hours_bot_max - hours_top) - best_h_rect.height()).max(0.0);
        let h_shift = (h_slack * 0.35).min(h_slack);
        let h_y0 = hours_top + h_shift;
        let h_y1 = h_y0 + best_h_rect.height();
        if best_h_rect.right() <= wave_x_min_over_y(card, h_y0, h_y1) - clearance {
            best_h_rect = Rect::from_min_size(pos2(best_h_rect.left(), h_y0), best_h_rect.size());
        }
    }

    let sec_top = (bot_lim - sec_h).max(best_h_rect.bottom() + 2.0).min(bot_lim);
    let sec_wave_lim = wave_x_min_over_y(card, sec_top, bot_lim) - clearance;
    let sec_w = (sec_wave_lim - left_lim).clamp(0.0, bounds.width() * 0.34);
    let seconds = Rect::from_min_max(pos2(left_lim, sec_top), pos2(left_lim + sec_w, bot_lim));

    let date = has_date.then(|| {
        let date_bot = (top_lim + date_h).min(best_m_rect.top() - 2.0).max(top_lim);
        let date_wave_lim = wave_x_max_over_y(card, top_lim, date_bot) + clearance;
        let date_w = (right_lim - date_wave_lim).clamp(0.0, bounds.width() * 0.42);
        Rect::from_min_max(pos2(right_lim - date_w, top_lim), pos2(right_lim, date_bot))
    });

    DualChamberLayout {
        hours: best_h_rect,
        minutes: best_m_rect,
        seconds,
        date,
    }
}

#[cfg(test)]
fn dual_chamber_digit_bounds(bounds: Rect, card: Rect) -> [Rect; 2] {
    let layout = dual_chamber_layout(bounds, card, false);
    [layout.hours, layout.minutes]
}

pub(super) fn paint_dual_chamber(
    painter: &Painter,
    bounds: Rect,
    card: Rect,
    time: LocalDateTime,
    date: Option<String>,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (light, dark) = dual_chamber_tones(palette, role);
    let layout = dual_chamber_layout(bounds, card, date.is_some());
    let [hours, minutes] = [layout.hours, layout.minutes];
    if hours.is_positive() && minutes.is_positive() {
        let digits = [(hours, time.hour, dark), (minutes, time.minute, light)];
        let fitted = digits.map(|(rect, value, ink)| {
            fit_clock_galley(painter, format!("{value:02}"), ink, font_display_black_round, rect.size())
        });
        let shared_size = fitted[0].job.sections[0].format.font_id.size
            .min(fitted[1].job.sections[0].format.font_id.size);
        for ((rect, _, ink), galley) in digits.into_iter().zip(fitted) {
            let galley = if galley.job.sections[0].format.font_id.size == shared_size {
                galley
            } else {
                painter.layout_no_wrap(
                    galley.text().to_owned(),
                    font_display_black_round(painter.ctx(), shared_size),
                    ink,
                )
            };
            let ink_bounds = optical_bounds(&galley);
            painter.galley(rect.center() - ink_bounds.center().to_vec2(), galley, ink);
        }
    }
    if let (Some(date), Some(date_rect)) = (date, layout.date) {
        paint_aligned_text(
            painter,
            date_rect,
            date,
            light,
            font_semibold,
            Align2::RIGHT_CENTER,
        );
    }
    let seconds_font = if card.width() > card.height() {
        font_display_light
    } else {
        font_display_tall_thin
    };
    paint_aligned_text(
        painter,
        layout.seconds,
        format!(":{:02}", time.second),
        dark,
        seconds_font,
        Align2::LEFT_CENTER,
    );
}

/// Paints the foreground clock face inside `bounds` (assuming full-bleed card surface was already
/// painted by `paint_card_surface` when `style` is a card clock).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_face(
    painter: &Painter,
    bounds: Rect,
    aspect: f32,
    style: ClockStyle,
    time: ClockTime,
    palette: &M3ePalette,
    lang: AppLanguage,
    show_embedded_date: bool,
    role: BentoSurfaceRole,
) {
    if !bounds.is_positive() || !painter.clip_rect().intersects(bounds) {
        return;
    }
    let clipped = painter.with_clip_rect(bounds.expand(0.5).intersect(painter.clip_rect()));
    let now = time.date_time;
    let hh = || format!("{:02}", now.hour);
    let mm = || format!("{:02}", now.minute);
    let date = || show_embedded_date.then(|| time.date(lang));
    let face = |w, h| Face::new(&clipped, bounds, vec2(w, h));
    match style {
        ClockStyle::Pixel2x2 => pixel(&clipped, bounds, aspect, now, palette, role),
        ClockStyle::TiltedPill => tilted_pill(&clipped, bounds, aspect, hh(), mm(), palette, role),
        ClockStyle::CondensedSplit => condensed_split(&clipped, bounds, aspect, now, palette, role),
        ClockStyle::LeafCookie12 => analog(face(200., 200.), time, date(), palette, role, true),
        ClockStyle::KineticWedge => analog(face(200., 200.), time, None, palette, role, false),
        ClockStyle::OrbitalBead => orbital(face(224., 224.), now, hh(), mm(), date(), palette),
        ClockStyle::ChronoEq => chrono_eq(&clipped, bounds, now, date(), palette),
        ClockStyle::DualChamber => {
            paint_dual_chamber(&clipped, bounds, bounds, now, date(), palette, role)
        }
    }
}

/// Standalone preview/tile paint: draws the full-bleed card surface (for card clocks) directly
/// into `bounds` with `corner_radius`, then paints the clock face inside `bounds`.
pub(super) fn paint_preview(
    painter: &Painter,
    bounds: Rect,
    corner_radius: CornerRadius,
    style: ClockStyle,
    time: ClockTime,
    palette: &M3ePalette,
    lang: AppLanguage,
) {
    if !bounds.is_positive() || !painter.clip_rect().intersects(bounds) {
        return;
    }
    let preview_role = BentoSurfaceRole::SecondaryContainer;
    if !is_frameless(style) {
        paint_card_surface(painter, bounds, corner_radius, style, palette, preview_role);
    }
    let inner = if is_frameless(style) || style == ClockStyle::DualChamber {
        bounds
    } else {
        bounds.shrink2(vec2(
            (bounds.width() * 0.04).min(6.0),
            (bounds.height() * 0.04).min(6.0),
        ))
    };
    paint_face(
        painter,
        inner,
        layout_aspect(bounds),
        style,
        time,
        palette,
        lang,
        true,
        preview_role,
    );
}

#[cfg(test)]
pub(super) fn paint(
    painter: &Painter,
    bounds: Rect,
    style: ClockStyle,
    time: ClockTime,
    palette: &M3ePalette,
    lang: AppLanguage,
) {
    let r = (bounds.width().min(bounds.height()) * 0.16)
        .round()
        .clamp(4.0, 20.0) as u8;
    paint_preview(painter, bounds, CornerRadius::same(r), style, time, palette, lang);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bong::config::{M3eColorScheme, M3eConfig, M3eContrast};

    fn test_time() -> ClockTime {
        ClockTime {
            date_time: LocalDateTime {
                year: 2026,
                month: 12,
                day: 25,
                weekday: 5,
                hour: 10,
                minute: 9,
                second: 49,
            },
            fraction: Duration::from_millis(250),
        }
    }

    #[test]
    fn clock_styles_roundtrip_and_missing_config_field_defaults_to_pixel() {
        for style in STYLES {
            let config = M3eConfig {
                clock_style: style,
                ..M3eConfig::default()
            };
            let json = serde_json::to_value(&config).unwrap();
            assert_eq!(serde_json::from_value::<M3eConfig>(json).unwrap(), config);
        }
        let old: M3eConfig = serde_json::from_str(r#"{"show_clock_widget":true}"#).unwrap();
        assert!(old.show_clock_widget);
        assert_eq!(old.clock_style, ClockStyle::Pixel2x2);
    }

    #[test]
    fn repaint_waits_for_the_exact_visible_clock_boundary() {
        for (i, style) in STYLES.into_iter().enumerate() {
            let expected = if i < 3 { 10_750 } else { 750 };
            assert_eq!(
                test_time().next_repaint(style),
                Duration::from_millis(expected)
            );
        }
    }

    #[test]
    fn clock_aspect_ratio_switches_landscape_vs_portrait_and_chrono_eq_fills_bounds() {
        let landscape = Rect::from_min_size(pos2(20.0, 20.0), vec2(420.0, 180.0));
        let portrait = Rect::from_min_size(pos2(20.0, 20.0), vec2(180.0, 260.0));
        let square = Rect::from_min_size(pos2(20.0, 20.0), vec2(200.0, 200.0));
        assert!(is_landscape_layout(layout_aspect(landscape)));
        assert!(!is_landscape_layout(layout_aspect(portrait)));
        assert!(!is_landscape_layout(layout_aspect(square)));

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let palette = super::super::color::generate_palette(
            [185, 216, 156],
            M3eColorScheme::Rainbow,
            M3eContrast::Standard,
            true,
        );

        // Verify Pixel2x2 switches from horizontal single-row (landscape) to 2-row stacked (portrait).
        let run_face = |rect: Rect, style: ClockStyle| {
            ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    paint_face(
                        ui.painter(),
                        rect,
                        layout_aspect(rect),
                        style,
                        test_time(),
                        &palette,
                        AppLanguage::En,
                        false,
                        BentoSurfaceRole::SecondaryContainer,
                    );
                });
            })
        };

        let px_land = run_face(landscape, ClockStyle::Pixel2x2);
        let text_bounds = |out: &egui::FullOutput| {
            out.shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    Shape::Text(t) => Some(t.galley.mesh_bounds.translate(t.pos.to_vec2())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let land_text = text_bounds(&px_land);
        assert_eq!(land_text.len(), 2);
        assert!(land_text[0].right() < landscape.center().x);
        assert!(land_text[1].left() > landscape.center().x);
        let port_text = text_bounds(&run_face(portrait, ClockStyle::Pixel2x2));
        assert_eq!(port_text.len(), 4);
        assert!(port_text[..2].iter().all(|rect| rect.bottom() < portrait.center().y));
        assert!(port_text[2..].iter().all(|rect| rect.top() > portrait.center().y));

        // Verify ChronoEq fills >= 82% of width AND >= 80% of height in both tall & wide tiles.
        for rect in [portrait, landscape] {
            let eq_out = run_face(rect, ClockStyle::ChronoEq);
            let mut union = Rect::NOTHING;
            for cs in &eq_out.shapes {
                if let Shape::Rect(r) = &cs.shape {
                    if r.rect.width() < ctx.screen_rect().width() * 0.9 && rect.intersects(r.rect) {
                        union = union.union(r.rect);
                    }
                }
            }
            assert!(
                union.width() >= rect.width() * 0.82,
                "ChronoEq width {:.1} must fill >= 82% of {:.1}",
                union.width(),
                rect.width()
            );
            assert!(
                union.height() >= rect.height() * 0.80,
                "ChronoEq height {:.1} must fill >= 80% of {:.1}",
                union.height(),
                rect.height()
            );
        }
    }

    #[test]
    fn condensed_split_and_dual_chamber_keep_their_typographic_hierarchy() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let palette = super::super::color::generate_palette(
            [70, 130, 220],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut now = test_time();
        now.date_time.hour = 12;
        now.date_time.minute = 48;

        for aspect in [0.85, 1.0, 1.65, 2.19, 2.2, 2.55] {
            let bounds = Rect::from_min_size(pos2(10., 10.), vec2(160. * aspect, 160.));
            for style in [ClockStyle::CondensedSplit, ClockStyle::DualChamber] {
                let out = ctx.run(egui::RawInput::default(), |ctx| {
                    let painter = ctx.layer_painter(egui::LayerId::background());
                    paint_face(
                        &painter,
                        bounds,
                        aspect,
                        style,
                        now,
                        &palette,
                        AppLanguage::En,
                        false,
                        BentoSurfaceRole::SecondaryContainer,
                    );
                });
                let glyphs = |digits: &str| {
                    out.shapes
                        .iter()
                        .find_map(|cs| match &cs.shape {
                            Shape::Text(t) if t.galley.job.text == digits => Some((
                                t.galley.job.sections[0].format.font_id.family.clone(),
                                t.galley.mesh_bounds.translate(t.pos.to_vec2()),
                            )),
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("{style:?} missed {digits}"))
                };
                let (hour_face, hour) = glyphs("12");
                let (minute_face, minute) = glyphs("48");
                let family = |name: &'static str| egui::FontFamily::Name(name.into());
                if style == ClockStyle::CondensedSplit {
                    let (period_face, period) = glyphs("PM");
                    if aspect >= LANDSCAPE_ASPECT_THRESHOLD && bounds.width().min(bounds.height()) >= 120.0 {
                        assert_eq!(hour_face, family("m3e_alarm_wide_hours"));
                        assert_eq!(minute_face, family("m3e_alarm_wide_minutes"));
                    } else {
                        assert_eq!(hour_face, family("m3e_alarm_hours"));
                        assert_eq!(minute_face, family("m3e_alarm_minutes"));
                    }
                    assert_eq!(period_face, font_semibold(&ctx, 16.0).family);
                    assert!(hour.right() < minute.left());
                    assert!(hour.height() > minute.height() * 1.2);
                    let safe_bounds = bounds.expand(0.5);
                    assert!([hour, minute, period]
                        .into_iter()
                        .all(|glyphs| safe_bounds.contains_rect(glyphs)));
                    assert!((hour.top() - minute.top()).abs() < 0.01);
                    assert!((hour.bottom() - period.bottom()).abs() < 0.01);
                    assert!(minute.bottom() < period.top());
                    assert!((minute.center().x - period.center().x).abs() < 1.0);
                    assert!(out
                        .shapes
                        .iter()
                        .all(|cs| matches!(cs.shape, Shape::Text(_))));
                } else {
                    let (_, seconds) = glyphs(&format!(":{:02}", now.date_time.second));
                    assert_eq!(hour_face, minute_face);
                    assert_eq!(hour_face, family("m3e_display_black_round"));
                    let layout = dual_chamber_layout(bounds, bounds, false);
                    assert!(hour.right() < wave_x_min_over_y(bounds, hour.top(), hour.bottom()) + 0.5);
                    assert!(minute.left() > wave_x_max_over_y(bounds, minute.top(), minute.bottom()) - 0.5);
                    assert!(!hour.intersects(minute), "{aspect}: HH {hour:?} overlapped MM {minute:?}");
                    assert!(!hour.intersects(seconds), "{aspect}: HH {hour:?} overlapped :SS {seconds:?}");
                    assert!(!minute.intersects(seconds), "{aspect}: MM {minute:?} overlapped :SS {seconds:?}");
                    for (digits, cell) in [hour, minute].into_iter().zip([layout.hours, layout.minutes]) {
                        assert!(cell.expand(0.5).contains_rect(digits), "{aspect}: {digits:?} outside {cell:?}");
                    }
                    assert!([hour, minute].into_iter().zip([layout.hours, layout.minutes]).any(|(digits, cell)|
                        digits.width() >= cell.width() * 0.85 || digits.height() >= cell.height() * 0.85
                    ));
                }
            }
        }
    }

    #[test]
    fn dual_chamber_shares_font_size_in_equal_boxes_below_clock_chrome() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let palette = super::super::color::generate_palette(
            [70, 130, 220], M3eColorScheme::Expressive, M3eContrast::Standard, true,
        );
        for size in [vec2(174.0, 260.0), vec2(230.0, 230.0), vec2(320.0, 140.0)] {
            let card = Rect::from_min_size(Pos2::ZERO, size);
            let bounds = Rect::from_min_max(pos2(16.0, 46.0), card.max - vec2(16.0, 36.0));
            let boxes = dual_chamber_digit_bounds(bounds, card);
            assert!((boxes[0].size() - boxes[1].size()).length() < 0.001);
            assert!(boxes.into_iter().all(|rect| bounds.contains_rect(rect)));
            let mut time = test_time().date_time;
            time.hour = 11;
            time.minute = 58;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                paint_dual_chamber(
                    &ctx.layer_painter(egui::LayerId::background()), bounds, card, time, None,
                    &palette, BentoSurfaceRole::SecondaryContainer,
                );
            });
            let digits: Vec<_> = out.shapes.iter().filter_map(|entry| match &entry.shape {
                Shape::Text(text) if matches!(text.galley.text(), "11" | "58") => Some(text),
                _ => None,
            }).collect();
            let [hour, minute] = digits.as_slice() else { panic!("missing clock digits") };
            assert_eq!(hour.galley.job.sections[0].format.font_id, minute.galley.job.sections[0].format.font_id);
            for (text, bounds) in [hour, minute].into_iter().zip(boxes) {
                assert!(bounds.expand(0.01).contains_rect(text.galley.mesh_bounds.translate(text.pos.to_vec2())));
            }
        }
    }

    #[test]
    fn dual_chamber_zero_overlap_and_no_wave_collision_across_aspects() {
        for aspect in [0.65_f32, 0.85, 1.0, 1.4, 1.8, 2.2, 2.6] {
            let card = Rect::from_min_size(Pos2::ZERO, vec2(180.0 * aspect, 180.0));
            for has_date in [false, true] {
                let bounds = if has_date {
                    card
                } else {
                    Rect::from_min_max(pos2(14.0, 42.0), card.max - vec2(14.0, 32.0))
                };
                let l = dual_chamber_layout(bounds, card, has_date);
                assert!(bounds.expand(0.5).contains_rect(l.hours));
                assert!(bounds.expand(0.5).contains_rect(l.minutes));
                assert!(bounds.expand(0.5).contains_rect(l.seconds));
                assert!(!l.hours.intersects(l.minutes));
                assert!(!l.hours.intersects(l.seconds));
                assert!(!l.minutes.intersects(l.seconds));
                for i in 0..=16 {
                    let hy = egui::lerp(l.hours.top()..=l.hours.bottom(), i as f32 / 16.0);
                    assert!(
                        l.hours.right() < dual_chamber_wave_x(card, hy),
                        "aspect={aspect} has_date={has_date}: HH collided with wave at y={hy}"
                    );
                    let my = egui::lerp(l.minutes.top()..=l.minutes.bottom(), i as f32 / 16.0);
                    assert!(
                        l.minutes.left() > dual_chamber_wave_x(card, my),
                        "aspect={aspect} has_date={has_date}: MM collided with wave at y={my}"
                    );
                }
                if let Some(d) = l.date {
                    assert!(bounds.expand(0.5).contains_rect(d));
                    assert!(!d.intersects(l.minutes));
                    assert!(!d.intersects(l.hours));
                    assert!(d.left() > dual_chamber_wave_x(card, d.bottom()));
                }
                if aspect >= 1.8 {
                    assert!(
                        l.hours.height() >= bounds.height() * 0.50,
                        "wide aspect={aspect} must give HH tall box, got {} / {}",
                        l.hours.height(),
                        bounds.height()
                    );
                }
            }
        }
    }

    #[test]
    fn condensed_split_minutes_fill_tall_height_with_clear_period_gap() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let palette = super::super::color::generate_palette(
            [70, 130, 220], M3eColorScheme::Expressive, M3eContrast::Standard, true,
        );
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(300.0, 160.0));
        let mut now = test_time();
        now.date_time.hour = 10;
        now.date_time.minute = 48;
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            condensed_split(&p, bounds, layout_aspect(bounds), now.date_time, &palette, BentoSurfaceRole::SecondaryContainer);
        });
        let find = |s: &str| {
            out.shapes.iter().find_map(|cs| match &cs.shape {
                Shape::Text(t) if t.galley.job.text == s => Some(t.galley.mesh_bounds.translate(t.pos.to_vec2())),
                _ => None,
            }).unwrap()
        };
        let (hh, mm, am) = (find("10"), find("48"), find("AM"));
        assert!(
            mm.height() >= hh.height() * 0.68,
            "expected tall minutes (>= 0.68 * hour), got {} vs {}",
            mm.height(),
            hh.height()
        );
        assert!(
            am.top() - mm.bottom() >= 2.9,
            "expected >= 3px gap between minutes and AM, got {}",
            am.top() - mm.bottom()
        );
    }

    #[test]
    fn condensed_split_wide_hour_font_is_heavier_than_wide_minutes() {
        fn font_weight(ttf: &[u8]) -> u16 {
            // Each sfnt directory entry contains the four-byte tag and table offset.
            let table_count = usize::from(u16::from_be_bytes(ttf[4..6].try_into().unwrap()));
            let entry = ttf[12..12 + table_count * 16].as_chunks::<16>().0.iter()
                .find(|entry| &entry[..4] == b"OS/2").expect("OS/2 font table");
            let offset = u32::from_be_bytes(entry[8..12].try_into().unwrap()) as usize;
            u16::from_be_bytes(ttf[offset + 4..offset + 6].try_into().unwrap())
        }

        let hours = font_weight(include_bytes!("../../../assets/fonts/GoogleSansFlex-AlarmWideHours.ttf"));
        let minutes = font_weight(include_bytes!("../../../assets/fonts/GoogleSansFlex-AlarmWideMinutes.ttf"));
        assert_eq!(hours, 620);
        assert!(hours > minutes);
    }

    #[test]
    fn condensed_split_aligns_rendered_edges_for_every_time_in_tall_and_wide_tiles() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let palette = super::super::color::generate_palette(
            [70, 130, 220],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        for size in [vec2(90., 230.), vec2(300., 110.)] {
            let bounds = Rect::from_min_size(pos2(10., 10.), size);
            let times: Vec<_> = (0..24).flat_map(|h| (0..60).map(move |m| (h, m))).collect();
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx
                    .layer_painter(egui::LayerId::background())
                    .with_clip_rect(bounds);
                for &(hour, minute) in &times {
                    let now = LocalDateTime {
                        hour,
                        minute,
                        ..test_time().date_time
                    };
                    condensed_split(
                        &painter,
                        bounds,
                        layout_aspect(bounds),
                        now,
                        &palette,
                        BentoSurfaceRole::SecondaryContainer,
                    );
                }
            });
            assert_eq!(out.shapes.len(), times.len() * 3);
            let (groups, _) = out.shapes.as_chunks::<3>();
            for (group, &(h, m)) in groups.iter().zip(&times) {
                let glyph_bounds = |i: usize| match &group[i].shape {
                    Shape::Text(text) => text.galley.mesh_bounds.translate(text.pos.to_vec2()),
                    _ => panic!("expected clock text"),
                };
                let [hour, minute, period] = [0, 1, 2].map(glyph_bounds);
                assert!(
                    (hour.top() - minute.top()).abs() < 0.01,
                    "{size:?} {h:02}:{m:02}"
                );
                assert!(
                    (hour.bottom() - period.bottom()).abs() < 0.01,
                    "{size:?} {h:02}:{m:02}"
                );
                assert!(hour.right() < minute.left().min(period.left()));
                assert!(minute.bottom() < period.top());
                let center = hour.union(minute).union(period).center().x;
                let shift = center - bounds.center().x;
                if (h + 11) % 12 + 1 >= 10 {
                    assert!((-0.01..=8.01).contains(&shift), "{size:?} {h:02}:{m:02}: {shift}");
                } else {
                    assert!(shift.abs() < 0.01, "{size:?} {h:02}:{m:02}: {shift}");
                }
                assert!(
                    [hour, minute, period]
                        .into_iter()
                        .all(|rect| bounds.expand(0.5).contains_rect(rect))
                );
            }
        }
    }

    #[test]
    fn condensed_split_four_responsive_tiers_select_expected_fonts_and_stay_unclipped() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let palette = super::super::color::generate_palette(
            [70, 130, 220],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let now = test_time();
        let cases = [
            (vec2(100., 80.), CondensedSplitTier::CompactPicker, "m3e_alarm_hours", "m3e_alarm_minutes"),
            (vec2(200., 200.), CondensedSplitTier::Standard, "m3e_alarm_hours", "m3e_alarm_minutes"),
            (vec2(380., 160.), CondensedSplitTier::WideLandscape, "m3e_alarm_wide_hours", "m3e_alarm_wide_minutes"),
            (vec2(380., 360.), CondensedSplitTier::LargeHero, "m3e_alarm_hours", "m3e_alarm_minutes"),
        ];
        for (size, expected_tier, exp_h, exp_m) in cases {
            let bounds = Rect::from_min_size(pos2(10., 10.), size);
            assert_eq!(condensed_split_tier(bounds), expected_tier);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_face(
                    &painter,
                    bounds,
                    layout_aspect(bounds),
                    ClockStyle::CondensedSplit,
                    now,
                    &palette,
                    AppLanguage::En,
                    false,
                    BentoSurfaceRole::SecondaryContainer,
                );
            });
            let mut found = Vec::new();
            for cs in &out.shapes {
                if let Shape::Text(t) = &cs.shape {
                    let r = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                    assert!(bounds.expand(0.5).contains_rect(r), "{expected_tier:?}: clipped {r:?} outside {bounds:?}");
                    found.push((
                        t.galley.job.text.clone(),
                        t.galley.job.sections[0].format.font_id.family.clone(),
                    ));
                }
            }
            assert_eq!(found.len(), 3, "{expected_tier:?} should render HH, MM, AM/PM");
            assert_eq!(found[0].1, egui::FontFamily::Name(exp_h.into()));
            assert_eq!(found[1].1, egui::FontFamily::Name(exp_m.into()));
            assert_eq!(found[2].1, font_semibold(&ctx, 16.0).family);
        }
    }

    #[test]
    fn chrono_eq_values_are_centered_contrasting_and_clear_of_the_cap() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let mut now = test_time().date_time;
        now.hour = 0;
        now.minute = 48;
        now.second = 0;

        let seeds = [
            [110, 92, 224],
            [128, 24, 60],
            bong::config::M3eColorPreset::Rose.seed_rgb(),
            bong::config::M3eColorPreset::OceanBlue.seed_rgb(),
        ];
        let schemes = M3eColorScheme::ALL
            .into_iter()
            .flat_map(|scheme| seeds.map(|seed| (scheme, seed)));
        for (scheme, seed) in schemes {
            for dark in [false, true] {
                for contrast in M3eContrast::ALL {
                    let palette =
                        super::super::color::generate_palette(seed, scheme, contrast, dark);
                    for size in [vec2(64., 210.), vec2(150., 150.), vec2(370., 112.)] {
                        let bounds = Rect::from_min_size(pos2(10., 10.), size);
                        let out = ctx.run(egui::RawInput::default(), |ctx| {
                            let painter = ctx.layer_painter(egui::LayerId::background());
                            chrono_eq(&painter, bounds, now, None, &palette);
                        });
                        let rects: Vec<_> = out
                            .shapes
                            .iter()
                            .filter_map(|cs| match &cs.shape {
                                Shape::Rect(rect) => Some(rect),
                                _ => None,
                            })
                            .collect();
                        let texts: Vec<_> = out
                            .shapes
                            .iter()
                            .filter_map(|cs| match &cs.shape {
                                Shape::Text(text) => Some(text),
                                _ => None,
                            })
                            .collect();
                        assert_eq!(rects.len(), 6);
                        assert_eq!(texts.len(), 6);
                        let value_font = &texts[0].galley.job.sections[0].format.font_id;
                        assert_eq!(
                            value_font.family,
                            egui::FontFamily::Name("m3e_display_round".into()),
                        );
                        for (idx, unit) in ["HR", "MIN", "SEC"].into_iter().enumerate() {
                            let track = rects[idx * 2];
                            let fill = rects[idx * 2 + 1];
                            let value = texts[idx * 2];
                            let unit_text = texts[idx * 2 + 1];
                            let glyph_bounds = |text: &egui::epaint::TextShape| {
                                text.galley.mesh_bounds.translate(text.pos.to_vec2())
                            };
                            assert!(
                                contrast_ratio(track.fill, palette.surface_container_high) >= 1.10,
                                "{scheme:?} {seed:?} {unit} track vs. card"
                            );
                            let value_bounds = glyph_bounds(value);
                            let unit_bounds = glyph_bounds(unit_text);
                            assert_eq!(unit_text.galley.job.text, unit);
                            assert_eq!(value.galley.job.text, if idx == 1 { "48" } else { "00" });
                            assert_eq!(
                                &value.galley.job.sections[0].format.font_id,
                                value_font,
                            );
                            assert!(fill.rect.contains_rect(value_bounds));
                            assert!((value_bounds.center().y - fill.rect.center().y).abs() < 0.5);
                            if idx != 1 {
                                assert!(
                                    (value_bounds.center().x - fill.rect.center().x).abs() < 0.5
                                );
                            }
                            assert!(
                                contrast_ratio(fill.fill, track.fill) >= 3.0,
                                "{scheme:?} {unit} track"
                            );
                            assert!(
                                contrast_ratio(fill.fill, palette.surface_container_high) >= 3.0,
                                "{scheme:?} {unit} card"
                            );
                            assert!(
                                contrast_ratio(value.fallback_color, fill.fill) >= 4.5,
                                "{scheme:?} {unit} ink"
                            );
                            let inset = (track.rect.height().min(track.rect.width()) * 0.225)
                                .clamp(8.0, 14.0);
                            assert!(unit_bounds.right() <= track.rect.right() - inset + 0.5);
                            assert!(unit_bounds.left() > fill.rect.right());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn chrono_eq_bars_stretch_proportionally_and_avoid_pitch_black_tracks() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let mut now = test_time().date_time;
        now.hour = 1;
        now.minute = 20;
        now.second = 18;
        let palette = super::super::color::generate_palette(
            bong::config::M3eColorPreset::Rose.seed_rgb(),
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let bounds = Rect::from_min_size(pos2(10.0, 10.0), vec2(220.0, 150.0));
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            chrono_eq(&painter, bounds, now, None, &palette);
        });
        let rects: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Rect(rect) => Some(rect),
                _ => None,
            })
            .collect();
        assert_eq!(rects.len(), 6);
        let hr_w = rects[1].rect.width();
        let min_w = rects[3].rect.width();
        let sec_w = rects[5].rect.width();
        assert!(
            min_w > sec_w && sec_w > hr_w + 6.0,
            "expected MIN ({min_w:.1}) > SEC ({sec_w:.1}) > HR ({hr_w:.1})"
        );
        // Track surface must be lifted from raw surface_container_lowest (never pitch-black).
        let track_fill = rects[0].fill;
        assert_ne!(track_fill, palette.surface_container_lowest);
        assert!(
            u16::from(track_fill.r()) + u16::from(track_fill.g()) + u16::from(track_fill.b()) > 55,
            "track_fill {track_fill:?} is too dark / pitch-black"
        );
    }

    #[test]
    fn all_clock_styles_stay_inside_portrait_landscape_and_preview_bounds() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let palette = super::super::color::generate_palette(
            [185, 216, 156],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        for style in STYLES {
            for size in [
                vec2(430., 188.),
                vec2(188., 270.),
                vec2(86., 60.),
                vec2(54., 98.),
            ] {
                let rect = Rect::from_min_size(pos2(30.0, 30.0), size);
                let out = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        paint(
                            ui.painter(),
                            rect,
                            style,
                            test_time(),
                            &palette,
                            AppLanguage::En,
                        );
                    });
                });
                let faces: Vec<_> = out
                    .shapes
                    .iter()
                    .filter(|item| match &item.shape {
                        Shape::Rect(r) => {
                            r.rect.size() != egui::Vec2::ZERO
                                && rect.intersects(r.rect)
                                && r.rect.size() != ctx.screen_rect().size()
                        }
                        Shape::Mesh(_) | Shape::Text(_) | Shape::Path(_) | Shape::Circle(_) => true,
                        _ => false,
                    })
                    .collect();
                assert!(!faces.is_empty(), "{style:?} emitted no shapes");
                for item in faces {
                    let ink = item.shape.visual_bounding_rect().intersect(item.clip_rect);
                    assert!(
                        rect.expand(0.5).contains_rect(ink),
                        "{style:?} {size:?}: {ink:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn kinetic_wedge_dial_differs_from_surface_and_has_no_outer_stroke() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let palette = super::super::color::generate_palette(
            [70, 130, 220],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(120.0, 120.0));

        let wedge_out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint(ui.painter(), rect, ClockStyle::KineticWedge, test_time(), &palette, AppLanguage::En);
            });
        });
        let dial = wedge_out
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Circle(c) if c.radius >= 40.0 => Some(c.fill),
                _ => None,
            })
            .expect("KineticWedge dial");
        for backdrop in [
            palette.surface,
            palette.surface_container_lowest,
            palette.bg_base,
        ] {
            assert!(
                contrast_ratio(dial, backdrop) >= 1.40,
                "dial {dial:?} vs {backdrop:?}"
            );
        }

        assert!(!wedge_out.shapes.iter().any(|item| matches!(
            &item.shape,
            Shape::Circle(dial) if dial.radius >= 40.0 && !dial.stroke.is_empty()
        )));
    }

    #[test]
    fn analog_clocks_use_primary_container_with_aa_contrast_across_all_presets() {
        for preset in crate::ui::m3e::settings::PALETTE_PRESETS {
            for is_dark in [true, false] {
                let palette = super::super::color::generate_palette(
                    preset.seed_rgb(),
                    M3eColorScheme::Expressive,
                    M3eContrast::Standard,
                    is_dark,
                );
                let (bg, fg, _accent) =
                    clock_role_colors(&palette, BentoSurfaceRole::SecondaryContainer, true);
                assert_eq!(
                    bg, palette.primary_container,
                    "{preset:?} dark={is_dark} must use primary_container, not dull secondary_container"
                );
                assert_eq!(fg, palette.on_primary_container);
                let dial_bg = palette.primary_container;
                let tick_ink = strong_aa(dial_bg, palette.on_primary_container, palette.primary);
                let hour_tone = strong_aa(dial_bg, palette.primary, palette.on_primary_container);
                let minute_tone =
                    strong_aa(dial_bg, palette.on_primary_container, palette.primary);
                assert!(contrast_ratio(dial_bg, tick_ink) >= 4.5, "{preset:?} dark={is_dark} tick");
                assert!(
                    contrast_ratio(dial_bg, hour_tone) >= 4.5,
                    "{preset:?} dark={is_dark} hour"
                );
                assert!(
                    contrast_ratio(dial_bg, minute_tone) >= 4.5,
                    "{preset:?} dark={is_dark} minute"
                );
            }
        }
    }

    #[test]
    fn card_and_frameless_clock_styles_match_spec() {
        let ctx = egui::Context::default();
        let palette = super::super::color::generate_palette(
            [185, 216, 156],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let card_rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(240.0, 180.0));
        for style in STYLES {
            let expected_frameless = matches!(
                style,
                ClockStyle::TiltedPill
                    | ClockStyle::LeafCookie12
                    | ClockStyle::KineticWedge
                    | ClockStyle::OrbitalBead
            );
            assert_eq!(is_frameless(style), expected_frameless, "{style:?}");
            let mut inks = None;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                inks = Some(paint_card_surface(
                    &painter,
                    card_rect,
                    CornerRadius::same(24),
                    style,
                    &palette,
                    BentoSurfaceRole::SecondaryContainer,
                ));
            });
            let rect_count = out
                .shapes
                .iter()
                .filter(|cs| matches!(cs.shape, Shape::Rect(_)))
                .count();
            if expected_frameless {
                assert_eq!(rect_count, 0, "{style:?} must emit 0 outer card rects");
                let inks = inks.unwrap();
                assert!(inks.date_pill_bg.is_some());
                assert!(inks.greeting_pill_bg.is_some());
                assert!(contrast_ratio(palette.surface_container_high, inks.date_fg) >= 4.5);
                assert!(contrast_ratio(palette.surface_container_high, inks.greeting_fg) >= 4.5);
            } else {
                assert_eq!(rect_count, 1, "{style:?} must paint full-block card surface");
            }
        }
    }
}
