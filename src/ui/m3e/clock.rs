use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use bong::config::{AppLanguage, ClockStyle};
use bong::db::{local_now, LocalDateTime};
use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::fonts::{
    font_display_black_round, font_display_light, font_display_round, font_display_slant_bold,
    font_display_ultra_tall, font_display_wide,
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
pub(super) fn is_landscape_layout(bounds: Rect) -> bool {
    bounds.width() / bounds.height().max(1.0) >= LANDSCAPE_ASPECT_THRESHOLD
}

#[derive(Clone, Copy)]
pub(super) struct CardChromeInks {
    pub(super) date_fg: Color32,
    pub(super) date_pill_bg: Option<Color32>,
    pub(super) emblem_fg: Color32,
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

    /// Paints a smooth cubic Bézier vector digit inside the target box `[center, size]`.
    fn vector_digit(&self, center: Pos2, size: Vec2, value: u8, fill: Color32, hole_bg: Color32) {
        let rect = self.box_at(center, size);
        let digit = &vector_digits()[usize::from(value.min(9))];
        let map = |p: Pos2| {
            pos2(
                rect.left() + p.x * (rect.width() / 100.0),
                rect.top() + p.y * (rect.height() / 100.0),
            )
        };
        self.painter
            .add(Shape::mesh(digit.outline.mesh(map, &[], fill)));
        for hole in &digit.holes {
            self.painter
                .add(Shape::mesh(hole.mesh(map, &[], hole_bg)));
        }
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
    if !rect.is_positive() {
        return;
    }
    let ctx = painter.ctx();
    let layout = |px: f32| painter.layout_no_wrap(text.clone(), face(ctx, px.max(6.0)), ink);
    let mut font_size = (rect.height() * 1.05).max(6.0);
    let mut galley = layout(font_size);
    let bounds = if galley.mesh_bounds.is_positive() {
        galley.mesh_bounds
    } else {
        Rect::from_min_size(Pos2::ZERO, galley.size())
    };
    let fit = (rect.width() / bounds.width().max(1.0))
        .min(rect.height() / bounds.height().max(1.0));
    if !(0.94..=1.06).contains(&fit) {
        font_size = (font_size * fit.clamp(0.25, 1.45)).max(6.0);
        galley = layout(font_size);
    }
    let gb = if galley.mesh_bounds.is_positive() {
        galley.mesh_bounds
    } else {
        Rect::from_min_size(Pos2::ZERO, galley.size())
    };
    let pos = rect.center() - gb.center().to_vec2();
    painter
        .with_clip_rect(rect.expand(0.5).intersect(painter.clip_rect()))
        .galley(pos, galley, ink);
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

/// Resolves multi-role container + ink + contrasting secondary/tertiary accent for clock cards,
/// honoring the Bento graph solver role rather than hard-locking clocks to `primary_container`.
fn clock_role_colors(
    palette: &M3ePalette,
    role: BentoSurfaceRole,
    prefer_accent_container: bool,
) -> (Color32, Color32, Color32) {
    let effective = if prefer_accent_container && !role.is_accent_container() {
        BentoSurfaceRole::SecondaryContainer
    } else {
        role
    };
    let (bg, fg, _) = effective.resolve(palette);
    let accent_candidate = match effective {
        BentoSurfaceRole::PrimaryContainer => palette.tertiary,
        BentoSurfaceRole::SecondaryContainer => palette.tertiary,
        BentoSurfaceRole::TertiaryContainer => palette.primary,
        _ => palette.tertiary,
    };
    // Avoid equal-lightness saturated hues side-by-side: fall back to secondary/primary/fg with >=3:1 contrast.
    let accent = if contrast_ratio(bg, accent_candidate) >= 3.0
        && contrast_ratio(fg, accent_candidate) >= 1.15
    {
        accent_candidate
    } else if contrast_ratio(bg, palette.primary) >= 3.0 {
        palette.primary
    } else if contrast_ratio(bg, palette.secondary) >= 3.0 {
        palette.secondary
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
        BentoSurfaceRole::SecondaryContainer => {
            if contrast_ratio(palette.tertiary, palette.secondary_container) >= 4.5 {
                (palette.tertiary, palette.secondary_container)
            } else {
                (palette.on_secondary_container, palette.secondary_container)
            }
        }
        BentoSurfaceRole::TertiaryContainer => {
            if contrast_ratio(palette.primary, palette.tertiary_container) >= 4.5 {
                (palette.primary, palette.tertiary_container)
            } else {
                (palette.on_tertiary_container, palette.tertiary_container)
            }
        }
        _ => (palette.primary, palette.on_primary),
    };
    light_and_dark(a, b)
}

/// Paints the full-bleed card surface for card-based clocks (`Pixel2x2`, `CondensedSplit`,
/// `ChronoEq`, `DualChamber`) directly into `card_rect` with `card_r`.
/// Frameless clocks paint no outer rectangular box.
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
        | ClockStyle::OrbitalBead => CardChromeInks {
            date_fg: palette.on_surface,
            date_pill_bg: None,
            emblem_fg: strong_tone(palette.surface, palette.tertiary, palette.primary),
            greeting_fg: palette.on_surface,
            greeting_pill_bg: None,
        },
        ClockStyle::Pixel2x2 | ClockStyle::ChronoEq => {
            let (fill, ink, accent) = clock_role_colors(palette, role, false);
            painter.rect_filled(card_rect, card_r, fill);
            let pill = mix_rgb(fill, ink, 0.10);
            CardChromeInks {
                date_fg: ink,
                date_pill_bg: Some(pill),
                emblem_fg: strong_tone(fill, accent, ink),
                greeting_fg: ink,
                greeting_pill_bg: None,
            }
        }
        ClockStyle::CondensedSplit => {
            let (fill, ink, accent) = clock_role_colors(palette, role, true);
            painter.rect_filled(card_rect, card_r, fill);
            let pill = mix_rgb(fill, ink, 0.10);
            CardChromeInks {
                date_fg: ink,
                date_pill_bg: Some(pill),
                emblem_fg: strong_tone(fill, accent, ink),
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
            let clipped = painter.with_clip_rect(card_rect.expand(0.5).intersect(painter.clip_rect()));
            clipped.add(Shape::mesh(dual_chamber_silhouette().mesh(
                |p| pos2(card_rect.left() + p.x * sx, card_rect.top() + p.y * sy),
                &rounded_rect(card_rect, radii),
                light,
            )));
            CardChromeInks {
                date_fg: dark,
                date_pill_bg: Some(unorm_tint(light, 0.90)),
                emblem_fg: light,
                greeting_fg: light,
                greeting_pill_bg: Some(unorm_tint(dark, 0.86)),
            }
        }
    }
}

struct VectorDigit {
    outline: Polygon,
    holes: Vec<Polygon>,
}

fn cubic_superellipse(cx: f32, cy: f32, rx: f32, ry: f32, k: f32) -> Polygon {
    Polygon::new(sample_path(
        [cx, cy - ry],
        &[
            Cubic([cx + rx * k, cy - ry], [cx + rx, cy - ry * k], [cx + rx, cy]),
            Cubic([cx + rx, cy + ry * k], [cx + rx * k, cy + ry], [cx, cy + ry]),
            Cubic([cx - rx * k, cy + ry], [cx - rx, cy + ry * k], [cx - rx, cy]),
            Cubic([cx - rx, cy - ry * k], [cx - rx * k, cy - ry], [cx, cy - ry]),
        ],
    ))
}

fn digit_six_points() -> Vec<Pos2> {
    sample_path(
        [64., 2.],
        &[
            Cubic([80., 2.], [88., 7.], [88., 15.]),
            Cubic([88., 22.], [82., 26.], [73., 26.]),
            Cubic([64., 26.], [58., 22.], [52., 22.]),
            Cubic([39., 22.], [32., 30.], [30., 42.]),
            Cubic([38., 36.], [47., 34.], [56., 34.]),
            Cubic([83., 34.], [98., 48.], [98., 67.]),
            Cubic([98., 86.], [80., 98.], [50., 98.]),
            Cubic([20., 98.], [2., 85.], [2., 62.]),
            Line([2., 48.]),
            Cubic([2., 18.], [24., 2.], [64., 2.]),
        ],
    )
}

/// Smooth cubic Bézier expressive vector digits (`0..=9`) with zero sharp polygonal kinks.
/// Every polygon automatically emits a 1px AA feather skirt via `art_geometry::add_aa_fringe`.
fn vector_digits() -> &'static [VectorDigit; 10] {
    static DIGITS: OnceLock<[VectorDigit; 10]> = OnceLock::new();
    DIGITS.get_or_init(|| {
        let six_pts = digit_six_points();
        let nine_pts: Vec<Pos2> = six_pts
            .iter()
            .map(|p| pos2(100.0 - p.x, 100.0 - p.y))
            .collect();
        [
            // 0: plush rounded pill/clover with clean hollow oval counter
            VectorDigit {
                outline: cubic_superellipse(50., 50., 46., 49., 0.68),
                holes: vec![cubic_superellipse(50., 50., 18., 24., 0.62)],
            },
            // 1: plush rounded stem, curved beak, and soft pill foot
            VectorDigit {
                outline: Polygon::new(sample_path(
                    [44., 2.],
                    &[
                        Line([58., 2.]),
                        Cubic([65., 2.], [67., 6.], [67., 14.]),
                        Line([67., 75.]),
                        Line([80., 75.]),
                        Cubic([89., 75.], [92., 80.], [92., 86.5]),
                        Cubic([92., 93.], [89., 98.], [80., 98.]),
                        Line([20., 98.]),
                        Cubic([11., 98.], [8., 93.], [8., 86.5]),
                        Cubic([8., 80.], [11., 75.], [20., 75.]),
                        Line([37., 75.]),
                        Line([37., 32.]),
                        Cubic([30., 38.], [24., 42.], [18., 42.]),
                        Cubic([10., 42.], [7., 37.], [7., 31.]),
                        Cubic([7., 24.], [12., 20.], [21., 14.]),
                        Cubic([31., 8.], [38., 2.], [44., 2.]),
                    ],
                )),
                holes: vec![],
            },
            // 2: plush circular top arch sweeping into a fluid cubic diagonal + rounded base
            VectorDigit {
                outline: Polygon::new(sample_path(
                    [50., 2.],
                    &[
                        Cubic([80., 2.], [96., 16.], [96., 34.]),
                        Cubic([96., 52.], [76., 60.], [52., 72.]),
                        Line([86., 72.]),
                        Cubic([95., 72.], [98., 78.], [98., 85.]),
                        Cubic([98., 92.], [94., 98.], [86., 98.]),
                        Line([14., 98.]),
                        Cubic([5., 98.], [2., 92.], [2., 83.]),
                        Cubic([2., 66.], [22., 56.], [48., 46.]),
                        Cubic([63., 40.], [67., 36.], [67., 31.]),
                        Cubic([67., 24.], [60., 21.], [49., 21.]),
                        Cubic([37., 21.], [31., 26.], [31., 34.]),
                        Cubic([31., 41.], [24., 44.], [15., 44.]),
                        Cubic([6., 44.], [2., 39.], [2., 32.]),
                        Cubic([2., 14.], [20., 2.], [50., 2.]),
                    ],
                )),
                holes: vec![],
            },
            // 3: optically balanced plush upper and lower cubic bowls
            VectorDigit {
                outline: Polygon::new(sample_path(
                    [48., 2.],
                    &[
                        Cubic([79., 2.], [95., 14.], [95., 29.]),
                        Cubic([95., 40.], [87., 46.], [78., 49.]),
                        Cubic([89., 52.], [98., 60.], [98., 72.]),
                        Cubic([98., 88.], [80., 98.], [48., 98.]),
                        Cubic([20., 98.], [2., 88.], [2., 72.]),
                        Cubic([2., 63.], [8., 59.], [16., 59.]),
                        Cubic([25., 59.], [31., 63.], [31., 70.]),
                        Cubic([31., 76.], [39., 79.], [49., 79.]),
                        Cubic([61., 79.], [68., 75.], [68., 68.]),
                        Cubic([68., 61.], [61., 57.], [47., 57.]),
                        Cubic([39., 57.], [35., 54.], [35., 49.]),
                        Cubic([35., 44.], [39., 41.], [47., 41.]),
                        Cubic([60., 41.], [66., 37.], [66., 31.]),
                        Cubic([66., 24.], [59., 21.], [48., 21.]),
                        Cubic([38., 21.], [31., 24.], [31., 30.]),
                        Cubic([31., 37.], [25., 40.], [17., 40.]),
                        Cubic([9., 40.], [4., 36.], [4., 28.]),
                        Cubic([4., 13.], [20., 2.], [48., 2.]),
                    ],
                )),
                holes: vec![],
            },
            // 4: soft rounded stem + diagonal with clean rounded triangular counter
            VectorDigit {
                outline: Polygon::new(sample_path(
                    [55., 2.],
                    &[
                        Line([74., 2.]),
                        Cubic([83., 2.], [86., 7.], [86., 15.]),
                        Line([86., 57.]),
                        Line([90., 57.]),
                        Cubic([96., 57.], [98., 62.], [98., 68.]),
                        Cubic([98., 75.], [96., 79.], [90., 79.]),
                        Line([86., 79.]),
                        Line([86., 87.]),
                        Cubic([86., 95.], [82., 98.], [72., 98.]),
                        Line([66., 98.]),
                        Cubic([58., 98.], [55., 95.], [55., 87.]),
                        Line([55., 79.]),
                        Line([14., 79.]),
                        Cubic([5., 79.], [2., 74.], [2., 66.]),
                        Cubic([2., 59.], [5., 53.], [11., 45.]),
                        Line([44., 8.]),
                        Cubic([48., 3.], [52., 2.], [55., 2.]),
                    ],
                )),
                holes: vec![Polygon::new(sample_path(
                    [51., 30.],
                    &[
                        Cubic([54., 30.], [55., 32.], [55., 36.]),
                        Line([55., 52.]),
                        Cubic([55., 56.], [53., 57.], [49., 57.]),
                        Line([36., 57.]),
                        Cubic([32., 57.], [31., 55.], [34., 51.]),
                        Line([47., 33.]),
                        Cubic([49., 30.], [50., 30.], [51., 30.]),
                    ],
                ))],
            },
            // 5: plush rounded top cap + generous circular lower bowl
            VectorDigit {
                outline: Polygon::new(sample_path(
                    [18., 2.],
                    &[
                        Line([84., 2.]),
                        Cubic([92., 2.], [95., 6.], [95., 13.]),
                        Cubic([95., 20.], [92., 24.], [84., 24.]),
                        Line([36., 24.]),
                        Line([34., 37.]),
                        Cubic([42., 34.], [50., 33.], [58., 33.]),
                        Cubic([83., 33.], [98., 46.], [98., 66.]),
                        Cubic([98., 86.], [81., 98.], [51., 98.]),
                        Cubic([22., 98.], [2., 88.], [2., 72.]),
                        Cubic([2., 63.], [8., 59.], [17., 59.]),
                        Cubic([26., 59.], [31., 63.], [32., 70.]),
                        Cubic([34., 76.], [41., 79.], [50., 79.]),
                        Cubic([62., 79.], [68., 74.], [68., 65.]),
                        Cubic([68., 56.], [61., 51.], [48., 51.]),
                        Cubic([38., 51.], [31., 54.], [23., 56.]),
                        Cubic([12., 58.], [6., 54.], [7., 44.]),
                        Line([10., 13.]),
                        Cubic([11., 5.], [14., 2.], [18., 2.]),
                    ],
                )),
                holes: vec![],
            },
            // 6: sweeping top hook + plush circular lower bowl with oval counter
            VectorDigit {
                outline: Polygon::new(six_pts),
                holes: vec![cubic_superellipse(51., 67., 18., 13., 0.56)],
            },
            // 7: soft top slab + fluid cubic S-curve diagonal leg
            VectorDigit {
                outline: Polygon::new(sample_path(
                    [12., 2.],
                    &[
                        Line([88., 2.]),
                        Cubic([96., 2.], [98., 7.], [98., 15.]),
                        Cubic([98., 23.], [94., 30.], [87., 39.]),
                        Cubic([74., 55.], [66., 72.], [63., 88.]),
                        Cubic([62., 95.], [57., 98.], [48., 98.]),
                        Line([42., 98.]),
                        Cubic([33., 98.], [30., 94.], [31., 86.]),
                        Cubic([35., 66.], [45., 46.], [62., 25.]),
                        Line([26., 25.]),
                        Line([26., 32.]),
                        Cubic([26., 39.], [21., 42.], [14., 42.]),
                        Cubic([6., 42.], [2., 38.], [2., 30.]),
                        Line([2., 13.]),
                        Cubic([2., 5.], [6., 2.], [12., 2.]),
                    ],
                )),
                holes: vec![],
            },
            // 8: plush double-stacked circular bowls with smooth pinched waist & dual oval counters
            VectorDigit {
                outline: Polygon::new(sample_path(
                    [50., 2.],
                    &[
                        Cubic([78., 2.], [94., 13.], [94., 27.]),
                        Cubic([94., 37.], [87., 44.], [78., 48.]),
                        Cubic([90., 52.], [98., 60.], [98., 72.]),
                        Cubic([98., 88.], [80., 98.], [50., 98.]),
                        Cubic([20., 98.], [2., 88.], [2., 72.]),
                        Cubic([2., 60.], [10., 52.], [22., 48.]),
                        Cubic([13., 44.], [6., 37.], [6., 27.]),
                        Cubic([6., 13.], [22., 2.], [50., 2.]),
                    ],
                )),
                holes: vec![
                    cubic_superellipse(50., 29., 17., 10.5, 0.56),
                    cubic_superellipse(50., 70., 19., 12., 0.56),
                ],
            },
            // 9: symmetric 180° optical twin of 6
            VectorDigit {
                outline: Polygon::new(nine_pts),
                holes: vec![cubic_superellipse(49., 33., 18., 13., 0.56)],
            },
        ]
    })
}

fn pixel(
    painter: &Painter,
    bounds: Rect,
    time: LocalDateTime,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (bg, fg, accent) = clock_role_colors(palette, role, false);
    let h0 = time.hour / 10;
    let h1 = time.hour % 10;
    let m0 = time.minute / 10;
    let m1 = time.minute % 10;

    if is_landscape_layout(bounds) {
        // Wide horizontal row: real `DisplayWide` hours + stylized `:` particles + smooth vector minutes.
        let face = Face::new(painter, bounds, vec2(328., 116.));
        face.display_text(
            pos2(74., 58.),
            vec2(132., 96.),
            format!("{:02}", time.hour),
            fg,
            font_display_wide,
        );
        face.colon_particles(pos2(164., 58.), 80., accent, unorm_tint(fg, 0.72));
        face.vector_digit(pos2(222., 58.), vec2(62., 92.), m0, accent, bg);
        face.vector_digit(pos2(290., 58.), vec2(62., 92.), m1, accent, bg);
    } else {
        // Portrait / square 2×2 hybrid grid: real `DisplayBlackRound` hours + smooth cubic vector minutes.
        let face = Face::new(painter, bounds, vec2(176., 212.));
        face.display_text(
            pos2(46., 54.),
            vec2(76., 94.),
            h0.to_string(),
            fg,
            font_display_black_round,
        );
        face.display_text(
            pos2(130., 54.),
            vec2(76., 94.),
            h1.to_string(),
            fg,
            font_display_black_round,
        );
        face.vector_digit(pos2(46., 158.), vec2(74., 92.), m0, accent, bg);
        face.vector_digit(pos2(130., 158.), vec2(74., 92.), m1, accent, bg);
    }
}

fn tilted_pill(
    painter: &Painter,
    bounds: Rect,
    hh: String,
    mm: String,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (fill, ink, accent) = clock_role_colors(palette, role, true);
    if is_landscape_layout(bounds) {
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
    time: LocalDateTime,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (fill, ink, accent) = clock_role_colors(palette, role, true);
    let hour = (time.hour + 11) % 12 + 1;
    let am_pm = if time.hour < 12 { "AM" } else { "PM" };
    let m0 = time.minute / 10;
    let m1 = time.minute % 10;

    if is_landscape_layout(bounds) {
        let face = Face::new(painter, bounds, vec2(336., 116.));
        face.display_text(
            pos2(72., 58.),
            vec2(126., 94.),
            format!("{hour:02}"),
            ink,
            font_display_wide,
        );
        face.colon_particles(pos2(150., 58.), 76., accent, unorm_tint(ink, 0.72));
        face.vector_digit(pos2(198., 58.), vec2(52., 84.), m0, accent, fill);
        face.vector_digit(pos2(256., 58.), vec2(52., 84.), m1, accent, fill);
        let pill_bg = mix_rgb(fill, ink, 0.16);
        face.capsule(pos2(304., 42.), pos2(320., 42.), 18., pill_bg);
        face.disk(pos2(320., 42.), 6.2, accent);
        face.display_text(
            pos2(312., 76.),
            vec2(38., 26.),
            am_pm.into(),
            ink,
            font_display_light,
        );
    } else {
        let face = Face::new(painter, bounds, vec2(204., 176.));
        // Left: ultra-tall static axis hours; Right: smooth cubic vector minutes + AM/PM pill.
        face.display_text(
            pos2(54., 68.),
            vec2(88., 116.),
            format!("{hour:02}"),
            ink,
            font_display_ultra_tall,
        );
        face.vector_digit(pos2(128., 56.), vec2(44., 74.), m0, accent, fill);
        face.vector_digit(pos2(176., 56.), vec2(44., 74.), m1, accent, fill);
        face.display_text(
            pos2(152., 128.),
            vec2(64., 28.),
            am_pm.into(),
            ink,
            font_display_light,
        );
        let pill_bg = mix_rgb(fill, ink, 0.18);
        let dot_col = strong_tone(pill_bg, accent, ink);
        face.capsule(pos2(34., 142.), pos2(58., 142.), 22., pill_bg);
        face.disk(pos2(58., 142.), 7.4, dot_col);
    }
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
    let (role_bg, role_fg, accent_dot) = clock_role_colors(palette, role, true);
    let dial_bg = mix_rgb(palette.surface_container_lowest, role_bg, 0.28);
    let tick_ink = strong_tone(dial_bg, role_fg, Color32::WHITE);
    let hour_tone = strong_tone(dial_bg, palette.primary, Color32::WHITE);
    let minute_tone = strong_tone(dial_bg, role_fg, Color32::WHITE);
    let second_dot = strong_tone(dial_bg, accent_dot, hour_tone);

    let center = pos2(100., 100.);
    let now = time.date_time;
    let minute = f32::from(now.minute) + f32::from(now.second) / 60.;
    let hour_angle = angle((f32::from(now.hour % 12) + minute / 60.) / 12.);
    if leaf {
        let leaf_fill = mix_rgb(role_bg, palette.secondary, 0.22);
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
        face.painter.circle_stroke(
            face.point(center),
            96. * face.scale,
            Stroke::new((1.2 * face.scale).max(0.75), unorm_tint(palette.outline_variant, 0.45)),
        );
        let sweep = 75.0_f32.to_radians();
        let wedge = arc(center, 92., hour_angle - sweep * 0.5, sweep, 36).collect();
        face.polygon(&Polygon::sector(wedge, center), unorm_tint(second_dot, 0.30));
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

/// Full-bleed proportional `ChronoEq` scaling directly to `bounds` width & height
/// so equalizer bars and readouts fill tall, square, and wide tiles without dead space.
fn chrono_eq(
    painter: &Painter,
    bounds: Rect,
    time: LocalDateTime,
    date: Option<String>,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (card_bg, card_fg, _) = clock_role_colors(palette, role, false);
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
        paint_fitted_text(painter, left_rect, "CHRONO EQ".into(), card_fg, font_display_round);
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

    let minute = f32::from(time.minute) + f32::from(time.second) / 60.0;
    let rows = [
        (
            time.hour,
            (f32::from(time.hour) + minute / 60.0) / 24.0,
            "HR",
            palette.primary,
            palette.on_primary,
        ),
        (
            time.minute,
            minute / 60.0,
            "MIN",
            palette.secondary_container,
            palette.on_secondary_container,
        ),
        (
            time.second,
            f32::from(time.second) / 60.0,
            "SEC",
            palette.tertiary_container,
            palette.on_tertiary_container,
        ),
    ];

    let row_gap = (bars_rect.height() * 0.065).clamp(3.0, 12.0);
    let bar_h = ((bars_rect.height() - row_gap * 2.0) / 3.0).max(6.0);
    let radius = bar_h * 0.5;
    let track_bg = mix_rgb(card_bg, palette.surface_container_lowest, 0.45);
    let unit_col_w = (bars_rect.width() * 0.18).clamp(22.0, 48.0);
    let meter_max_w = (bars_rect.width() - unit_col_w - 4.0).max(bar_h);
    let min_fill_w = (meter_max_w * 0.28).max(bar_h * 1.05).min(meter_max_w);
    let wide = is_landscape_layout(bars_rect);
    let value_face = if wide {
        font_display_wide
    } else {
        font_display_black_round
    };

    for (i, (value, fraction, unit, fill, ink)) in rows.into_iter().enumerate() {
        let y = bars_rect.top() + i as f32 * (bar_h + row_gap);
        let track_rect = Rect::from_min_size(pos2(bars_rect.left(), y), vec2(bars_rect.width(), bar_h));
        let fill_w = (meter_max_w * fraction.clamp(0.0, 1.0)).max(min_fill_w);
        let fill_rect = Rect::from_min_size(track_rect.min, vec2(fill_w, bar_h));

        painter.rect_filled(track_rect, radius, track_bg);
        painter.rect_filled(fill_rect, radius, fill);

        let val_pad_x = (bar_h * 0.24).clamp(4.0, 14.0);
        let val_box_w = (fill_w - val_pad_x * 1.6).max(12.0).min(bar_h * 1.9);
        let val_rect = Rect::from_min_size(
            pos2(fill_rect.left() + val_pad_x, fill_rect.top() + bar_h * 0.14),
            vec2(val_box_w, bar_h * 0.72),
        );
        paint_fitted_text(painter, val_rect, format!("{value:02}"), ink, value_face);

        let unit_rect = Rect::from_min_size(
            pos2(track_rect.right() - unit_col_w - 2.0, track_rect.top() + bar_h * 0.24),
            vec2(unit_col_w, bar_h * 0.52),
        );
        paint_fitted_text(
            painter,
            unit_rect,
            unit.into(),
            strong_tone(track_bg, card_fg, palette.on_surface),
            font_semibold,
        );
    }
}

fn dual_chamber(
    painter: &Painter,
    bounds: Rect,
    time: LocalDateTime,
    hh: String,
    date: Option<String>,
    palette: &M3ePalette,
    role: BentoSurfaceRole,
) {
    let (light, dark) = dual_chamber_tones(palette, role);
    let m0 = time.minute / 10;
    let m1 = time.minute % 10;
    if is_landscape_layout(bounds) {
        let face = Face::new(painter, bounds, vec2(328., 116.));
        // Left light chamber: bold `DisplayWide` hours; Right dark chamber: smooth curved vector minutes.
        face.display_text(
            pos2(76., 54.),
            vec2(126., 84.),
            hh,
            dark,
            font_display_wide,
        );
        face.colon_particles(pos2(160., 56.), 72., light, unorm_tint(dark, 0.85));
        face.vector_digit(pos2(214., 58.), vec2(54., 84.), m0, light, dark);
        face.vector_digit(pos2(276., 58.), vec2(54., 84.), m1, light, dark);
        face.display_text(
            pos2(36., 98.),
            vec2(48., 20.),
            format!(":{:02}", time.second),
            dark,
            font_display_light,
        );
        if let Some(date) = date {
            face.text(pos2(276., 14.), vec2(84., 18.), date, light, false);
        }
    } else {
        let face = Face::new(painter, bounds, vec2(200., 188.));
        // Upper-left light chamber: `DisplayBlackRound` hours; Lower-right dark chamber: smooth curved vector minutes.
        face.display_text(
            pos2(58., 54.),
            vec2(88., 68.),
            hh,
            dark,
            font_display_black_round,
        );
        face.vector_digit(pos2(124., 126.), vec2(44., 66.), m0, light, dark);
        face.vector_digit(pos2(170., 126.), vec2(44., 66.), m1, light, dark);
        if let Some(date) = date {
            face.text(pos2(161., 26.), vec2(65., 19.), date, light, false);
        }
        face.display_text(
            pos2(30., 146.),
            vec2(47., 22.),
            format!(":{:02}", time.second),
            dark,
            font_display_light,
        );
    }
}

/// Paints the foreground clock face inside `bounds` (assuming full-bleed card surface was already
/// painted by `paint_card_surface` when `style` is a card clock).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_face(
    painter: &Painter,
    bounds: Rect,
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
        ClockStyle::Pixel2x2 => pixel(&clipped, bounds, now, palette, role),
        ClockStyle::TiltedPill => tilted_pill(&clipped, bounds, hh(), mm(), palette, role),
        ClockStyle::CondensedSplit => condensed_split(&clipped, bounds, now, palette, role),
        ClockStyle::LeafCookie12 => analog(face(200., 200.), time, date(), palette, role, true),
        ClockStyle::KineticWedge => analog(face(200., 200.), time, None, palette, role, false),
        ClockStyle::OrbitalBead => orbital(face(224., 224.), now, hh(), mm(), date(), palette),
        ClockStyle::ChronoEq => chrono_eq(&clipped, bounds, now, date(), palette, role),
        ClockStyle::DualChamber => dual_chamber(&clipped, bounds, now, hh(), date(), palette, role),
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
    let inner = if is_frameless(style) {
        bounds
    } else {
        bounds.shrink2(vec2(
            (bounds.width() * 0.04).min(6.0),
            (bounds.height() * 0.04).min(6.0),
        ))
    };
    paint_face(painter, inner, style, time, palette, lang, true, preview_role);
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
    fn all_ten_smooth_cubic_vector_digits_triangulate_cleanly_with_aa_skirts() {
        for (d, digit) in vector_digits().iter().enumerate() {
            let outline_mesh = digit.outline.mesh(|p| p, &[], Color32::WHITE);
            assert!(
                outline_mesh.is_valid() && !outline_mesh.indices.is_empty(),
                "digit {d} outline must triangulate"
            );
            assert!(
                outline_mesh.vertices.iter().all(|v| v.pos.is_finite()),
                "digit {d} outline has non-finite vertex"
            );
            assert!(
                outline_mesh
                    .vertices
                    .iter()
                    .any(|v| v.color == Color32::TRANSPARENT),
                "digit {d} outline must emit AA feather skirt"
            );
            for (h_idx, hole) in digit.holes.iter().enumerate() {
                let hole_mesh = hole.mesh(|p| p, &[], Color32::BLACK);
                assert!(
                    hole_mesh.is_valid() && !hole_mesh.indices.is_empty(),
                    "digit {d} hole {h_idx} must triangulate"
                );
            }
        }
    }

    #[test]
    fn clock_aspect_ratio_switches_landscape_vs_portrait_and_chrono_eq_fills_bounds() {
        let landscape = Rect::from_min_size(pos2(20.0, 20.0), vec2(420.0, 180.0));
        let portrait = Rect::from_min_size(pos2(20.0, 20.0), vec2(180.0, 260.0));
        let square = Rect::from_min_size(pos2(20.0, 20.0), vec2(200.0, 200.0));
        assert!(is_landscape_layout(landscape));
        assert!(!is_landscape_layout(portrait));
        assert!(!is_landscape_layout(square));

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
        let land_text_x: Vec<f32> = px_land
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Text(t) => Some(t.pos.x),
                _ => None,
            })
            .collect();
        let land_mesh_x: Vec<f32> = px_land
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Mesh(m) if !m.vertices.is_empty() => Some(m.calc_bounds().center().x),
                _ => None,
            })
            .collect();
        assert!(!land_text_x.is_empty() && !land_mesh_x.is_empty());
        assert!(
            land_mesh_x.iter().any(|&mx| mx > landscape.center().x),
            "landscape Pixel2x2 must place stylized vector minutes to the right of center"
        );
        assert!(
            land_text_x.iter().all(|&tx| tx < landscape.center().x),
            "landscape Pixel2x2 must place real DisplayWide hours to the left of center"
        );

        let px_port = run_face(portrait, ClockStyle::Pixel2x2);
        let port_mesh_y: Vec<f32> = px_port
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Mesh(m) if !m.vertices.is_empty() => Some(m.calc_bounds().center().y),
                _ => None,
            })
            .collect();
        assert!(
            port_mesh_y.iter().all(|&my| my > portrait.center().y),
            "portrait Pixel2x2 must place stylized vector minutes in the lower row"
        );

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
    fn kinetic_wedge_dial_differs_from_surface_and_pixel_digits_have_aa_skirts() {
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
        let has_distinct_dial = wedge_out.shapes.iter().any(|item| match &item.shape {
            Shape::Circle(c) => c.radius >= 40.0 && c.fill != palette.surface && c.fill != Color32::TRANSPARENT,
            _ => false,
        });
        assert!(has_distinct_dial, "KineticWedge dial backdrop must be visibly distinct from surface");

        let pixel_out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint(ui.painter(), rect, ClockStyle::Pixel2x2, test_time(), &palette, AppLanguage::En);
            });
        });
        let has_aa_mesh = pixel_out.shapes.iter().any(|item| match &item.shape {
            Shape::Mesh(m) => m.vertices.iter().any(|v| v.color == Color32::TRANSPARENT),
            _ => false,
        });
        assert!(has_aa_mesh, "Pixel2x2 vector digits must emit AA feather skirts");
    }
}
