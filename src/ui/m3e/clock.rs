use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use bong::config::{AppLanguage, ClockStyle};
use bong::db::{local_now, LocalDateTime};
use egui::{pos2, vec2, Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::fonts::font_display_slant;

use super::art_geometry::{
    arc, radial_wave, rotate, rounded_rect, rounded_vertices, sample_path,
    PathSegment::{Cubic, Line},
    Polygon,
};
use super::color::{contrast_ratio, M3ePalette};
use super::shell::{font_display, font_medium, font_semibold};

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
        let rect = self.box_at(center, size);
        let font = if display { font_display } else { font_semibold };
        let layout = |size| {
            self.painter
                .layout_no_wrap(text.clone(), font(self.painter.ctx(), size), ink)
        };
        let font_size = rect.height() * 0.92;
        let mut galley = layout(font_size);
        let factor =
            (rect.width() / galley.size().x.max(1.0)).min(rect.height() / galley.size().y.max(1.0));
        if factor < 1.0 {
            galley = layout(font_size * factor);
        }
        let pos = rect.center() - galley.size() * 0.5;
        self.painter.with_clip_rect(rect).galley(pos, galley, ink);
    }

    fn condensed(
        &self,
        center: Pos2,
        size: Vec2,
        text: String,
        ink: Color32,
        face: fn(&egui::Context, f32) -> egui::FontId,
    ) {
        let ctx = self.painter.ctx();
        let galley =
            self.painter
                .layout_no_wrap(text, face(ctx, (size.y * self.scale).max(8.0)), ink);
        let source = galley.mesh_bounds;
        let target = self.box_at(center, size);
        if !source.is_positive() {
            return;
        }
        let [width, height] = ctx.fonts(|fonts| fonts.font_image_size());
        let stretch = target.size() / source.size();
        for row in &galley.rows {
            let source_mesh = &row.visuals.mesh;
            if source_mesh.indices.is_empty() {
                continue;
            }
            let mut mesh = Mesh::with_texture(source_mesh.texture_id);
            mesh.indices.clone_from(&source_mesh.indices);
            mesh.vertices
                .extend(source_mesh.vertices.iter().map(|v| egui::epaint::Vertex {
                    pos: target.min + (v.pos - source.min) * stretch,
                    uv: pos2(v.uv.x / width as f32, v.uv.y / height as f32),
                    color: if v.color == Color32::TRANSPARENT {
                        Color32::TRANSPARENT
                    } else {
                        ink
                    },
                }));
            self.painter.add(Shape::mesh(mesh));
        }
    }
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

fn dual_chamber_tones(palette: &M3ePalette) -> (Color32, Color32) {
    light_and_dark(palette.primary, palette.on_primary)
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
) -> CardChromeInks {
    match style {
        ClockStyle::TiltedPill
        | ClockStyle::LeafCookie12
        | ClockStyle::KineticWedge
        | ClockStyle::OrbitalBead => CardChromeInks {
            date_fg: palette.on_surface,
            date_pill_bg: None,
            emblem_fg: strong_tone(palette.surface, palette.primary, palette.on_surface),
            greeting_fg: palette.on_surface,
            greeting_pill_bg: None,
        },
        ClockStyle::Pixel2x2 | ClockStyle::ChronoEq => {
            let fill = palette.surface_container_high;
            painter.rect_filled(card_rect, card_r, fill);
            let pill = mix_rgb(fill, palette.on_surface, 0.08);
            CardChromeInks {
                date_fg: palette.on_surface,
                date_pill_bg: Some(pill),
                emblem_fg: strong_tone(fill, palette.primary, palette.on_surface),
                greeting_fg: palette.on_surface,
                greeting_pill_bg: None,
            }
        }
        ClockStyle::CondensedSplit => {
            let fill = palette.primary_container;
            let ink = palette.on_primary_container;
            painter.rect_filled(card_rect, card_r, fill);
            let pill = mix_rgb(fill, ink, 0.10);
            CardChromeInks {
                date_fg: ink,
                date_pill_bg: Some(pill),
                emblem_fg: strong_tone(fill, ink, palette.primary),
                greeting_fg: ink,
                greeting_pill_bg: None,
            }
        }
        ClockStyle::DualChamber => {
            let (light, dark) = dual_chamber_tones(palette);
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

struct Digit {
    outline: Polygon,
    holes: Vec<Polygon>,
}

fn digit_polygon(vertices: &[(f32, f32)], rounding: f32) -> Polygon {
    let points: Vec<_> = vertices.iter().map(|&(x, y)| pos2(x, y)).collect();
    Polygon::new(rounded_vertices(&points, rounding))
}

fn pixel_digits() -> &'static [Digit; 10] {
    static DIGITS: OnceLock<[Digit; 10]> = OnceLock::new();
    DIGITS.get_or_init(|| {
        let digit = |outline: &[(f32, f32)], holes: &[&[(f32, f32)]]| Digit {
            outline: digit_polygon(outline, 0.24),
            holes: holes.iter().map(|hole| digit_polygon(hole, 0.24)).collect(),
        };
        [
            // 0: chunky tall oval-squircle with open counter
            digit(
                &[
                    (24., 0.),
                    (76., 0.),
                    (100., 18.),
                    (100., 82.),
                    (76., 100.),
                    (24., 100.),
                    (0., 82.),
                    (0., 18.),
                ],
                &[&[
                    (35., 23.),
                    (65., 23.),
                    (71., 30.),
                    (71., 70.),
                    (65., 77.),
                    (35., 77.),
                    (29., 70.),
                    (29., 30.),
                ]],
            ),
            // 1: balanced Android 16 chunky flag + stem + base
            digit(
                &[
                    (12., 21.),
                    (42., 0.),
                    (72., 0.),
                    (72., 74.),
                    (92., 74.),
                    (92., 100.),
                    (10., 100.),
                    (10., 74.),
                    (40., 74.),
                    (40., 34.),
                    (12., 48.),
                ],
                &[],
            ),
            // 2: chunky arch + bold diagonal + flat base
            digit(
                &[
                    (18., 0.),
                    (79., 0.),
                    (100., 17.),
                    (100., 40.),
                    (86., 54.),
                    (34., 74.),
                    (100., 74.),
                    (100., 100.),
                    (0., 100.),
                    (0., 72.),
                    (16., 56.),
                    (68., 35.),
                    (68., 25.),
                    (32., 25.),
                    (32., 40.),
                    (0., 40.),
                    (0., 17.),
                ],
                &[],
            ),
            // 3: bold symmetric upper & lower bowls
            digit(
                &[
                    (14., 0.),
                    (80., 0.),
                    (100., 16.),
                    (100., 38.),
                    (86., 49.),
                    (100., 61.),
                    (100., 84.),
                    (80., 100.),
                    (14., 100.),
                    (0., 86.),
                    (0., 64.),
                    (31., 64.),
                    (31., 76.),
                    (69., 76.),
                    (69., 60.),
                    (42., 60.),
                    (42., 39.),
                    (69., 39.),
                    (69., 24.),
                    (31., 24.),
                    (31., 34.),
                    (0., 34.),
                    (0., 14.),
                ],
                &[],
            ),
            // 4: chunky vertical stem + open triangular counter
            digit(
                &[
                    (44., 0.),
                    (86., 0.),
                    (86., 57.),
                    (100., 57.),
                    (100., 81.),
                    (86., 81.),
                    (86., 100.),
                    (56., 100.),
                    (56., 81.),
                    (0., 81.),
                    (0., 57.),
                ],
                &[&[(57., 23.), (57., 57.), (30., 57.)]],
            ),
            // 5: crisp top slab + full lower bowl
            digit(
                &[
                    (6., 0.),
                    (96., 0.),
                    (96., 24.),
                    (34., 24.),
                    (34., 37.),
                    (78., 37.),
                    (100., 52.),
                    (100., 83.),
                    (80., 100.),
                    (18., 100.),
                    (0., 85.),
                    (0., 66.),
                    (31., 66.),
                    (31., 76.),
                    (68., 76.),
                    (68., 61.),
                    (6., 61.),
                ],
                &[],
            ),
            // 6: chunky open lower bowl
            digit(
                &[
                    (24., 0.),
                    (87., 0.),
                    (100., 16.),
                    (100., 30.),
                    (69., 30.),
                    (69., 23.),
                    (35., 23.),
                    (30., 36.),
                    (78., 36.),
                    (100., 51.),
                    (100., 83.),
                    (78., 100.),
                    (22., 100.),
                    (0., 82.),
                    (0., 22.),
                ],
                &[&[
                    (33., 56.),
                    (67., 56.),
                    (71., 62.),
                    (71., 72.),
                    (66., 78.),
                    (34., 78.),
                    (29., 72.),
                    (29., 62.),
                ]],
            ),
            // 7: crisp cap + chunky diagonal leg
            digit(
                &[
                    (0., 0.),
                    (100., 0.),
                    (100., 27.),
                    (71., 58.),
                    (61., 100.),
                    (26., 100.),
                    (36., 55.),
                    (62., 27.),
                    (27., 27.),
                    (27., 42.),
                    (0., 42.),
                ],
                &[],
            ),
            // 8: balanced upper & lower counters
            digit(
                &[
                    (20., 0.),
                    (80., 0.),
                    (100., 16.),
                    (100., 37.),
                    (85., 49.),
                    (100., 62.),
                    (100., 84.),
                    (80., 100.),
                    (20., 100.),
                    (0., 84.),
                    (0., 62.),
                    (15., 49.),
                    (0., 37.),
                    (0., 16.),
                ],
                &[
                    &[(32., 21.), (68., 21.), (68., 38.), (32., 38.)],
                    &[(32., 61.), (68., 61.), (68., 79.), (32., 79.)],
                ],
            ),
            // 9: symmetric open upper bowl matching 6
            digit(
                &[
                    (22., 0.),
                    (78., 0.),
                    (100., 18.),
                    (100., 78.),
                    (76., 100.),
                    (13., 100.),
                    (0., 84.),
                    (0., 70.),
                    (31., 70.),
                    (31., 77.),
                    (65., 77.),
                    (70., 64.),
                    (22., 64.),
                    (0., 49.),
                    (0., 17.),
                ],
                &[&[
                    (33., 22.),
                    (67., 22.),
                    (71., 28.),
                    (71., 38.),
                    (66., 44.),
                    (34., 44.),
                    (29., 38.),
                    (29., 28.),
                ]],
            ),
        ]
    })
}

fn pixel(face: Face<'_>, time: LocalDateTime, palette: &M3ePalette, bg: Color32) {
    let digits = [
        time.hour / 10,
        time.hour % 10,
        time.minute / 10,
        time.minute % 10,
    ];
    let primary_ink = strong_tone(bg, palette.primary, palette.on_surface);
    let accent_tint = strong_tone(
        bg,
        mix_rgb(palette.on_surface, palette.tertiary, 0.30),
        palette.on_surface,
    );
    let primary_soft = strong_tone(
        bg,
        mix_rgb(primary_ink, palette.on_surface, 0.22),
        primary_ink,
    );
    let colors = [palette.on_surface, accent_tint, primary_ink, primary_soft];
    for (index, (&value, tone)) in digits.iter().zip(colors).enumerate() {
        let digit = &pixel_digits()[usize::from(value)];
        let origin = pos2(6.0 + (index % 2) as f32 * 82.0, 6.0 + (index / 2) as f32 * 102.0);
        let map = |p: Pos2| face.point(origin + vec2(p.x * 0.74, p.y * 0.94));
        face.painter
            .add(Shape::mesh(digit.outline.mesh(map, &[], tone)));
        for hole in &digit.holes {
            face.painter.add(Shape::mesh(hole.mesh(map, &[], bg)));
        }
    }
}

fn tilted_pill(face: Face<'_>, hh: String, mm: String, palette: &M3ePalette) {
    const PILL: Vec2 = vec2(142.0, 200.0);
    const TILT: f32 = -36.0;
    let center = pos2(96.0, 103.0);
    let fill = palette.primary_container;
    let ink = palette.on_primary_container;
    let boundary = rounded_rect(Rect::from_center_size(center, PILL), [PILL.x * 0.5; 4])
        .into_iter()
        .map(|p| rotate(p, center, TILT))
        .collect();
    face.polygon(&Polygon::fan(boundary, center), fill);
    let digit_width = PILL.x.min(PILL.y) * 0.44;
    let size = vec2(digit_width, digit_width * 0.76);
    let upper = rotate(center - vec2(0.0, 32.0), center, TILT);
    let lower = rotate(center + vec2(0.0, 32.0), center, TILT);
    face.condensed(upper, size, hh, unorm_tint(ink, 0.62), font_display);
    face.condensed(lower, size, mm, ink, font_display);
}

fn condensed_split(face: Face<'_>, time: LocalDateTime, mm: String, palette: &M3ePalette) {
    let fill = palette.primary_container;
    let ink = palette.on_primary_container;
    let hour = (time.hour + 11) % 12 + 1;
    face.condensed(
        pos2(58., 68.),
        vec2(78., 96.),
        format!("{hour:02}"),
        ink,
        font_medium,
    );
    face.condensed(pos2(156., 60.), vec2(54., 80.), mm, ink, font_medium);
    face.text(
        pos2(156., 124.),
        vec2(53., 25.),
        if time.hour < 12 { "AM" } else { "PM" }.into(),
        ink,
        false,
    );
    let pill_bg = mix_rgb(fill, ink, 0.18);
    let dot_col = strong_tone(pill_bg, palette.tertiary, palette.primary);
    face.capsule(pos2(33., 130.), pos2(55., 130.), 22., pill_bg);
    face.disk(pos2(55., 130.), 7.4, dot_col);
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
    leaf: bool,
) {
    let dial_bg = mix_rgb(palette.surface_container_lowest, palette.primary_container, 0.22);
    let tick_ink = strong_tone(dial_bg, palette.on_primary_container, Color32::WHITE);
    let hour_tone = strong_tone(dial_bg, palette.primary, Color32::WHITE);
    let minute_tone = strong_tone(dial_bg, palette.on_primary_container, Color32::WHITE);
    let accent_dot = strong_tone(dial_bg, palette.tertiary, hour_tone);

    let center = pos2(100., 100.);
    let now = time.date_time;
    let minute = f32::from(now.minute) + f32::from(now.second) / 60.;
    let hour_angle = angle((f32::from(now.hour % 12) + minute / 60.) / 12.);
    if leaf {
        let leaf_fill = mix_rgb(palette.primary_container, palette.primary, 0.18);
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
    face.disk(center, 4.6, accent_dot);
    let dot = polar(
        center,
        if leaf { 78. } else { 86. },
        angle(f32::from(now.second) / 60.),
    );
    face.disk(dot, 6.4, dial_bg);
    face.disk(dot, 4.3, accent_dot);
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
            Stroke::new(5.0 * face.scale, palette.primary),
        ));
    }
    let hour_y = if date.is_some() { 100. } else { 112. };
    face.condensed(
        pos2(112., hour_y),
        vec2(102., 68.),
        hh,
        palette.on_surface,
        font_display,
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
    let bead_fill = palette.primary_container;
    let bead_ink = palette.on_primary_container;
    face.disk(bead, 22., bead_fill);
    face.painter.circle_stroke(
        face.point(bead),
        22. * face.scale,
        Stroke::new((1.5 * face.scale).max(0.75), palette.primary),
    );
    face.text(bead, vec2(38., 25.), mm, bead_ink, true);
}

fn chrono_eq(
    face: Face<'_>,
    time: LocalDateTime,
    date: Option<String>,
    palette: &M3ePalette,
) {
    let show_header = date.is_some();
    if let Some(date) = date {
        face.text(
            pos2(67., 24.),
            vec2(105., 20.),
            "CHRONO EQ".into(),
            palette.on_surface,
            true,
        );
        face.text(
            pos2(200., 24.),
            vec2(85., 20.),
            date,
            palette.on_surface_variant,
            false,
        );
    }
    let minute = f32::from(time.minute) + f32::from(time.second) / 60.0;
    let rows = [
        (
            time.hour,
            (f32::from(time.hour) + minute / 60.0) / 24.,
            "HR",
            palette.primary,
            palette.on_primary,
        ),
        (
            time.minute,
            minute / 60.,
            "MIN",
            palette.primary_container,
            palette.on_primary_container,
        ),
        (
            time.second,
            f32::from(time.second) / 60.,
            "SEC",
            palette.secondary_container,
            palette.on_secondary_container,
        ),
    ];
    let h = if show_header { 32. } else { 38. };
    let start_y = if show_header { 58. } else { 32. };
    let stride_y = if show_header { 44. } else { 50. };
    let left = 13.;
    let w = 234.0_f32;
    let meter_w = w - 42.;
    let min_fill = (w * 0.24).max(48.0 / face.scale).min(meter_w);
    for (i, (value, fraction, unit, fill, ink)) in rows.into_iter().enumerate() {
        let y = start_y + i as f32 * stride_y;
        let rect = face.box_at(pos2(left + w * 0.5, y), vec2(w, h));
        let width = (meter_w * fraction).max(min_fill);
        let fill_rect = face.box_at(pos2(left + width * 0.5, y), vec2(width, h));
        face.painter.rect_filled(
            rect,
            h * 0.5 * face.scale,
            palette.surface_container_low,
        );
        face.painter
            .rect_filled(fill_rect, h * 0.5 * face.scale, fill);
        face.text(
            pos2(left + 22., y),
            vec2(30., 22.),
            format!("{value:02}"),
            ink,
            true,
        );
        face.text(
            pos2(left + w - 22., y),
            vec2(35., 18.),
            unit.into(),
            palette.on_surface,
            false,
        );
    }
}

fn dual_chamber(
    face: Face<'_>,
    time: LocalDateTime,
    hh: String,
    mm: String,
    date: Option<String>,
    palette: &M3ePalette,
) {
    let (light, dark) = dual_chamber_tones(palette);
    face.condensed(pos2(58., 56.), vec2(86., 68.), hh, dark, font_display);
    face.condensed(
        pos2(146., 125.),
        vec2(80., 66.),
        mm,
        light,
        font_display_slant,
    );
    if let Some(date) = date {
        face.text(pos2(161., 26.), vec2(65., 19.), date, light, false);
    }
    face.text(
        pos2(30., 146.),
        vec2(47., 22.),
        format!(":{:02}", time.second),
        dark,
        false,
    );
}

/// Paints the foreground clock face inside `bounds` (assuming full-bleed card surface was already
/// painted by `paint_card_surface` when `style` is a card clock).
pub(super) fn paint_face(
    painter: &Painter,
    bounds: Rect,
    style: ClockStyle,
    time: ClockTime,
    palette: &M3ePalette,
    lang: AppLanguage,
    show_embedded_date: bool,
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
        ClockStyle::Pixel2x2 => {
            pixel(face(168., 208.), now, palette, palette.surface_container_high);
        }
        ClockStyle::TiltedPill => tilted_pill(face(192., 206.), hh(), mm(), palette),
        ClockStyle::CondensedSplit => condensed_split(face(200., 157.), now, mm(), palette),
        ClockStyle::LeafCookie12 => analog(face(200., 200.), time, date(), palette, true),
        ClockStyle::KineticWedge => analog(face(200., 200.), time, None, palette, false),
        ClockStyle::OrbitalBead => orbital(face(224., 224.), now, hh(), mm(), date(), palette),
        ClockStyle::ChronoEq => chrono_eq(face(260., 168.), now, date(), palette),
        ClockStyle::DualChamber => dual_chamber(face(200., 188.), now, hh(), mm(), date(), palette),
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
    if !is_frameless(style) {
        paint_card_surface(painter, bounds, corner_radius, style, palette);
    }
    let inner = if is_frameless(style) {
        bounds
    } else {
        bounds.shrink2(vec2(
            (bounds.width() * 0.04).min(6.0),
            (bounds.height() * 0.04).min(6.0),
        ))
    };
    paint_face(painter, inner, style, time, palette, lang, true);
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
