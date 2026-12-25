use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use bong::config::{AppLanguage, ClockStyle};
use bong::db::{local_now, LocalDateTime};
use egui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use crate::ui::color::unorm_tint;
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
            outline: digit_polygon(outline, 0.27),
            holes: holes.iter().map(|hole| digit_polygon(hole, 0.25)).collect(),
        };
        [
            digit(
                &[
                    (25., 0.),
                    (75., 0.),
                    (100., 20.),
                    (100., 80.),
                    (75., 100.),
                    (25., 100.),
                    (0., 80.),
                    (0., 20.),
                ],
                &[&[
                    (38., 27.),
                    (62., 27.),
                    (69., 34.),
                    (69., 66.),
                    (62., 73.),
                    (38., 73.),
                    (31., 66.),
                    (31., 34.),
                ]],
            ),
            digit(
                &[
                    (12., 23.),
                    (42., 0.),
                    (72., 0.),
                    (72., 72.),
                    (93., 72.),
                    (93., 100.),
                    (9., 100.),
                    (9., 72.),
                    (40., 72.),
                    (40., 36.),
                    (12., 50.),
                ],
                &[],
            ),
            digit(
                &[
                    (18., 0.),
                    (78., 0.),
                    (100., 17.),
                    (100., 41.),
                    (86., 55.),
                    (32., 74.),
                    (100., 74.),
                    (100., 100.),
                    (0., 100.),
                    (0., 70.),
                    (17., 55.),
                    (68., 34.),
                    (68., 27.),
                    (31., 27.),
                    (31., 42.),
                    (0., 42.),
                    (0., 17.),
                ],
                &[],
            ),
            digit(
                &[
                    (13., 0.),
                    (79., 0.),
                    (100., 17.),
                    (100., 38.),
                    (86., 48.),
                    (100., 62.),
                    (100., 83.),
                    (80., 100.),
                    (13., 100.),
                    (0., 87.),
                    (0., 64.),
                    (32., 64.),
                    (32., 75.),
                    (68., 75.),
                    (68., 61.),
                    (43., 61.),
                    (43., 38.),
                    (68., 38.),
                    (68., 25.),
                    (32., 25.),
                    (32., 35.),
                    (0., 35.),
                    (0., 13.),
                ],
                &[],
            ),
            digit(
                &[
                    (42., 0.),
                    (87., 0.),
                    (87., 57.),
                    (100., 57.),
                    (100., 81.),
                    (87., 81.),
                    (87., 100.),
                    (56., 100.),
                    (56., 81.),
                    (0., 81.),
                    (0., 56.),
                ],
                &[&[(57., 24.), (57., 57.), (31., 57.)]],
            ),
            digit(
                &[
                    (5., 0.),
                    (97., 0.),
                    (97., 25.),
                    (33., 25.),
                    (33., 37.),
                    (79., 37.),
                    (100., 53.),
                    (100., 82.),
                    (81., 100.),
                    (18., 100.),
                    (0., 85.),
                    (0., 66.),
                    (32., 66.),
                    (32., 75.),
                    (68., 75.),
                    (68., 62.),
                    (5., 62.),
                ],
                &[],
            ),
            digit(
                &[
                    (25., 0.),
                    (88., 0.),
                    (100., 17.),
                    (100., 32.),
                    (69., 32.),
                    (69., 24.),
                    (36., 24.),
                    (31., 37.),
                    (77., 37.),
                    (100., 53.),
                    (100., 82.),
                    (78., 100.),
                    (23., 100.),
                    (0., 81.),
                    (0., 25.),
                ],
                &[&[
                    (34., 59.),
                    (66., 59.),
                    (69., 65.),
                    (69., 72.),
                    (64., 77.),
                    (35., 77.),
                    (30., 72.),
                    (30., 65.),
                ]],
            ),
            digit(
                &[
                    (0., 0.),
                    (100., 0.),
                    (100., 28.),
                    (72., 57.),
                    (62., 100.),
                    (26., 100.),
                    (36., 55.),
                    (61., 28.),
                    (28., 28.),
                    (28., 43.),
                    (0., 43.),
                ],
                &[],
            ),
            digit(
                &[
                    (21., 0.),
                    (79., 0.),
                    (100., 16.),
                    (100., 36.),
                    (85., 49.),
                    (100., 61.),
                    (100., 83.),
                    (79., 100.),
                    (21., 100.),
                    (0., 83.),
                    (0., 61.),
                    (15., 49.),
                    (0., 36.),
                    (0., 16.),
                ],
                &[
                    &[(32., 24.), (68., 24.), (68., 39.), (32., 39.)],
                    &[(32., 61.), (68., 61.), (68., 77.), (32., 77.)],
                ],
            ),
            digit(
                &[
                    (22., 0.),
                    (77., 0.),
                    (100., 19.),
                    (100., 76.),
                    (76., 100.),
                    (15., 100.),
                    (0., 85.),
                    (0., 69.),
                    (31., 69.),
                    (31., 76.),
                    (64., 76.),
                    (69., 63.),
                    (23., 63.),
                    (0., 47.),
                    (0., 18.),
                ],
                &[&[
                    (34., 24.),
                    (64., 24.),
                    (69., 29.),
                    (69., 36.),
                    (65., 41.),
                    (34., 41.),
                    (31., 36.),
                    (31., 29.),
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
    let colors = [
        palette.on_surface,
        palette.tertiary,
        palette.tertiary,
        palette.primary,
    ];
    for (index, (&value, tone)) in digits.iter().zip(colors).enumerate() {
        let digit = &pixel_digits()[usize::from(value)];
        let origin = pos2((index % 2) as f32 * 89.0, (index / 2) as f32 * 101.0);
        let map = |p: Pos2| face.point(origin + vec2(p.x * 0.83, p.y * 0.95));
        face.painter
            .add(Shape::mesh(digit.outline.mesh(map, &[], tone)));
        for hole in &digit.holes {
            face.painter.add(Shape::mesh(hole.mesh(map, &[], bg)));
        }
    }
}

fn tilted_pill(face: Face<'_>, hh: String, mm: String, palette: &M3ePalette) {
    const PILL: Vec2 = vec2(144.0, 204.0);
    const TILT: f32 = -36.0;
    let center = pos2(122.0, 130.0);
    let (fill, ink) = light_and_dark(palette.tertiary, palette.on_tertiary);
    let boundary = rounded_rect(Rect::from_center_size(center, PILL), [PILL.x * 0.5; 4])
        .into_iter()
        .map(|p| rotate(p, center, TILT))
        .collect();
    face.polygon(&Polygon::fan(boundary, center), fill);
    let digit_width = PILL.x.min(PILL.y) * 0.42;
    // Both upright text boxes fit in the rotated capsule's inner rectangle.
    let size = vec2(digit_width, digit_width * 0.73);
    let upper = rotate(center - vec2(0.0, 32.0), center, TILT);
    let lower = rotate(center + vec2(0.0, 32.0), center, TILT);
    face.condensed(upper, size, hh, unorm_tint(ink, 0.56), font_display);
    face.condensed(lower, size, mm, ink, font_display);
}

fn condensed_split(face: Face<'_>, time: LocalDateTime, mm: String, palette: &M3ePalette) {
    let fill = palette.tertiary_container;
    let ink = palette.on_tertiary_container;
    face.painter.rect_filled(face.rect, 28.0 * face.scale, fill);
    let hour = (time.hour + 11) % 12 + 1;
    face.condensed(
        pos2(58., 70.),
        vec2(76., 96.),
        format!("{hour:02}"),
        ink,
        font_medium,
    );
    face.condensed(pos2(156., 62.), vec2(54., 80.), mm, ink, font_medium);
    face.text(
        pos2(156., 126.),
        vec2(53., 25.),
        if time.hour < 12 { "AM" } else { "PM" }.into(),
        ink,
        false,
    );
    let (accent, dark) = light_and_dark(palette.tertiary, palette.on_tertiary);
    face.capsule(pos2(33., 132.), pos2(55., 132.), 22., dark);
    face.disk(pos2(55., 132.), 7.4, accent);
}

fn angle(fraction: f32) -> f32 {
    TAU * fraction - FRAC_PI_2
}

fn polar(center: Pos2, radius: f32, angle: f32) -> Pos2 {
    center + Vec2::angled(angle) * radius
}

fn analog(face: Face<'_>, time: ClockTime, date: String, palette: &M3ePalette, leaf: bool) {
    let (light, dark) = light_and_dark(palette.surface, palette.on_surface);
    let minute_tone = strong_tone(dark, palette.primary, palette.on_primary);
    let hour_tone = strong_tone(dark, palette.tertiary, palette.on_tertiary);
    let center = pos2(100., 100.);
    let now = time.date_time;
    let minute = f32::from(now.minute) + f32::from(now.second) / 60.;
    let hour_angle = angle((f32::from(now.hour % 12) + minute / 60.) / 12.);
    if leaf {
        let leaf = rounded_rect(
            Rect::from_min_max(pos2(1., 1.), pos2(199., 199.)),
            [98., 98., 98., 16.],
        );
        face.polygon(&Polygon::fan(leaf, center), hour_tone);
        face.polygon(&radial_wave(center, 76., 5., 12, -90.), dark);
        face.text(pos2(100., 161.), vec2(55., 13.), date, light, false);
    } else {
        face.disk(center, 98., dark);
        let sweep = 75.0_f32.to_radians();
        let wedge = arc(center, 94., hour_angle - sweep * 0.5, sweep, 28).collect();
        face.polygon(&Polygon::sector(wedge, center), unorm_tint(hour_tone, 0.24));
        for y in [20., 180.] {
            face.disk(pos2(100., y), 4., light);
        }
        for x in [20., 180.] {
            face.capsule(pos2(x - 3., 100.), pos2(x + 3., 100.), 6., light);
        }
    }
    face.capsule(center, polar(center, 39., hour_angle), 17., hour_tone);
    face.capsule(
        center,
        polar(center, if leaf { 48. } else { 59. }, angle(minute / 60.)),
        12.,
        minute_tone,
    );
    face.disk(center, 9., dark);
    face.disk(center, 4.6, hour_tone);
    let dot = polar(
        center,
        if leaf { 76. } else { 89. },
        angle(f32::from(now.second) / 60.),
    );
    face.disk(dot, 6.2, dark);
    face.disk(dot, 4.1, minute_tone);
}

fn orbital(
    face: Face<'_>,
    time: LocalDateTime,
    hh: String,
    mm: String,
    date: String,
    palette: &M3ePalette,
) {
    let center = pos2(112., 112.);
    let fraction = (f32::from(time.minute) + f32::from(time.second) / 60.) / 60.;
    let ring = 85.;
    face.painter.circle_stroke(
        face.point(center),
        ring * face.scale,
        Stroke::new(4.5 * face.scale, palette.outline_variant),
    );
    if fraction > 0.0 {
        let sweep = TAU * fraction;
        let steps = (86. * fraction).ceil() as usize;
        let points = arc(center, ring, angle(0.0), sweep, steps)
            .map(|p| face.point(p))
            .collect();
        face.painter.add(Shape::line(
            points,
            Stroke::new(5.0 * face.scale, palette.primary),
        ));
    }
    face.condensed(
        pos2(112., 102.),
        vec2(100., 66.),
        hh,
        palette.on_surface,
        font_display,
    );
    face.text(
        pos2(112., 153.),
        vec2(88., 23.),
        date,
        palette.on_surface_variant,
        false,
    );
    let bead = polar(center, ring, angle(fraction));
    face.disk(bead, 23., palette.tertiary);
    face.text(bead, vec2(40., 26.), mm, palette.on_tertiary, true);
}

fn chrono_eq(face: Face<'_>, time: LocalDateTime, date: String, palette: &M3ePalette) {
    face.painter
        .rect_filled(face.rect, 24.0 * face.scale, palette.surface);
    face.text(
        pos2(67., 26.),
        vec2(105., 22.),
        "CHRONO EQ".into(),
        palette.on_surface,
        true,
    );
    face.text(
        pos2(200., 26.),
        vec2(85., 22.),
        date,
        palette.on_surface_variant,
        false,
    );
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
            palette.tertiary,
            palette.on_tertiary,
        ),
        (
            time.second,
            f32::from(time.second) / 60.,
            "SEC",
            palette.secondary,
            palette.on_secondary,
        ),
    ];
    let h = 32.;
    let left = 13.;
    let w = 234.0_f32;
    let meter_w = w - 42.;
    let min_fill = (w * 0.24).max(48.0 / face.scale).min(meter_w);
    for (i, (value, fraction, unit, fill, ink)) in rows.into_iter().enumerate() {
        let y = 59. + i as f32 * 44.;
        let rect = face.box_at(pos2(left + w * 0.5, y), vec2(w, h));
        let width = (meter_w * fraction).max(min_fill);
        let fill_rect = face.box_at(pos2(left + width * 0.5, y), vec2(width, h));
        face.painter.rect_filled(
            rect,
            h * 0.5 * face.scale,
            palette.surface_container_highest,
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
    date: String,
    palette: &M3ePalette,
) {
    static CHAMBER: OnceLock<Polygon> = OnceLock::new();
    let silhouette = CHAMBER.get_or_init(|| {
        Polygon::new(sample_path(
            [0., 0.],
            &[
                Line([136., 0.]),
                Cubic([114., 42.], [132., 76.], [94., 102.]),
                Cubic([58., 126.], [72., 164.], [46., 188.]),
                Line([0., 188.]),
            ],
        ))
    });
    let (light, dark) = light_and_dark(palette.primary, palette.on_primary);
    let radius = 22. * face.scale;
    face.painter.rect_filled(face.rect, radius, dark);
    face.painter.add(Shape::mesh(silhouette.mesh(
        |p| face.point(p),
        &rounded_rect(face.rect, [radius; 4]),
        light,
    )));
    face.condensed(pos2(58., 56.), vec2(86., 68.), hh, dark, font_display);
    face.condensed(
        pos2(146., 125.),
        vec2(80., 66.),
        mm,
        light,
        font_display_slant,
    );
    face.text(pos2(161., 26.), vec2(65., 19.), date, light, false);
    face.text(
        pos2(30., 146.),
        vec2(47., 22.),
        format!(":{:02}", time.second),
        dark,
        false,
    );
}

pub(super) fn paint(
    painter: &Painter,
    bounds: Rect,
    style: ClockStyle,
    time: ClockTime,
    palette: &M3ePalette,
    lang: AppLanguage,
) {
    if !bounds.is_positive() || !painter.clip_rect().intersects(bounds) {
        return;
    }
    let now = time.date_time;
    let hh = || format!("{:02}", now.hour);
    let mm = || format!("{:02}", now.minute);
    let date = || time.date(lang);
    let face = |w, h| Face::new(painter, bounds, vec2(w, h));
    match style {
        ClockStyle::Pixel2x2 => pixel(face(172., 196.), now, palette, palette.surface),
        ClockStyle::TiltedPill => tilted_pill(face(244., 260.), hh(), mm(), palette),
        ClockStyle::CondensedSplit => condensed_split(face(200., 157.), now, mm(), palette),
        ClockStyle::LeafCookie12 => analog(face(200., 200.), time, date(), palette, true),
        ClockStyle::KineticWedge => analog(face(200., 200.), time, String::new(), palette, false),
        ClockStyle::OrbitalBead => orbital(face(224., 224.), now, hh(), mm(), date(), palette),
        ClockStyle::ChronoEq => chrono_eq(face(260., 168.), now, date(), palette),
        ClockStyle::DualChamber => dual_chamber(face(200., 188.), now, hh(), mm(), date(), palette),
    }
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
}
