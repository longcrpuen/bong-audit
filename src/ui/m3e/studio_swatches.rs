use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use bong::config::M3eColorScheme;
use egui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2};

use crate::ui::color::unorm_tint;

use super::art_geometry::{
    arc, radial_wave, rotate, rounded_rect, rounded_vertices, sample_path, PathSegment,
    PathSegment::{Cubic as C, Line as L},
    Polygon,
};
use super::color::M3ePalette;

pub(super) struct SwatchMesh<const N: usize> {
    key: Option<(Vec2, [Color32; N])>,
    local: Mesh,
}

impl<const N: usize> Default for SwatchMesh<N> {
    fn default() -> Self {
        Self {
            key: None,
            local: Mesh::default(),
        }
    }
}

impl<const N: usize> SwatchMesh<N> {
    pub(super) fn paint(
        &mut self,
        painter: &Painter,
        rect: Rect,
        tones: [Color32; N],
        build: impl FnOnce(Vec2) -> Mesh,
    ) {
        let key = (rect.size(), tones);
        if self.key != Some(key) {
            self.local = build(rect.size());
            self.key = Some(key);
        }
        let mut mesh = self.local.clone();
        mesh.translate(rect.min.to_vec2());
        painter.add(Shape::mesh(mesh));
    }
}

struct PaletteWave {
    shape: Polygon,
    tone: usize,
    opacity: f32,
}

fn wave(tone: usize, start: [f32; 2], segments: &[PathSegment]) -> PaletteWave {
    PaletteWave {
        shape: Polygon::new(sample_path(start, segments)),
        tone,
        opacity: 1.0,
    }
}

fn palette_waves() -> &'static [Vec<PaletteWave>; 11] {
    static WAVES: OnceLock<[Vec<PaletteWave>; 11]> = OnceLock::new();
    WAVES.get_or_init(|| {
        let layer = |tone, shape| PaletteWave {
            shape,
            tone,
            opacity: 1.0,
        };
        let disk = |x, y, r| radial_wave(pos2(x, y), r, 0., 1, 0.);
        // Keep each inset comfortably inside its parent. Nested boundaries can overlap
        // without crossing, and oversize pieces can bleed through the card clip.
        [
            // Indigo: low vault with a wrapped beam and a circular pin.
            vec![
                wave(
                    1,
                    [-8., 35.],
                    &[
                        C([41., 33.], [57., 51.], [96., 51.]),
                        C([128., 51.], [150., 37.], [172., 39.]),
                        L([172., -12.]),
                        L([-8., -12.]),
                    ],
                ),
                layer(2, pill(pos2(99., 22.), vec2(96., 23.), 11.5, 6.)),
                layer(3, disk(128., 25., 7.)),
            ],
            // Emerald: an upright scalloped pier with a tall arcade and a low window.
            vec![
                wave(
                    2,
                    [96., -9.],
                    &[
                        C([101., 13.], [82., 21.], [87., 38.]),
                        C([90., 52.], [101., 63.], [97., 85.]),
                        L([177., 85.]),
                        L([177., -9.]),
                    ],
                ),
                layer(1, arch(pos2(131., 34.), vec2(47., 58.), 0.)),
                layer(3, pill(pos2(131., 48.), vec2(32., 16.), 8., 0.)),
            ],
            // Coral: a freestanding ascending ribbon with separate end inlays.
            vec![
                layer(1, pill(pos2(95., 15.), vec2(154., 39.), 19.5, -13.)),
                layer(2, pill(pos2(116., 10.), vec2(65., 23.), 11.5, -13.)),
                layer(3, disk(56., 24., 12.)),
            ],
            // Ocean Blue: an S-shaped shoreline and its crescent inlet.
            vec![
                wave(
                    2,
                    [112., -10.],
                    &[
                        C([141., 13.], [76., 24.], [83., 46.]),
                        C([87., 60.], [117., 64.], [108., 85.]),
                        L([174., 85.]),
                        L([174., -10.]),
                    ],
                ),
                wave(
                    1,
                    [147., 10.],
                    &[
                        C([111., 15.], [96., 31.], [103., 45.]),
                        C([110., 57.], [131., 59.], [146., 54.]),
                        C([119., 51.], [115., 38.], [122., 27.]),
                        C([128., 18.], [139., 14.], [147., 10.]),
                    ],
                ),
                layer(3, disk(143., 35., 10.)),
            ],
            // Honey: a scalloped canopy with a suspended flower and its center.
            vec![
                wave(
                    1,
                    [-10., 29.],
                    &[
                        C([10., 29.], [13., 18.], [32., 18.]),
                        C([53., 18.], [52., 37.], [72., 37.]),
                        C([96., 37.], [96., 56.], [121., 56.]),
                        C([145., 56.], [154., 38.], [172., 38.]),
                        L([172., -10.]),
                        L([-10., -10.]),
                    ],
                ),
                layer(3, radial_wave(pos2(120., 22.), 19., 3.5, 5, 12.)),
                layer(2, disk(120., 22., 8.)),
            ],
            // Monochrome: a stepped cornice and two offset horizontal ledges.
            vec![
                wave(
                    2,
                    [-10., 17.],
                    &[
                        L([56., 17.]),
                        C([71., 17.], [66., 30.], [82., 30.]),
                        L([105., 30.]),
                        C([122., 30.], [118., 55.], [135., 55.]),
                        L([174., 55.]),
                        L([174., -14.]),
                        L([-10., -14.]),
                    ],
                ),
                layer(1, pill(pos2(128., 12.), vec2(46., 13.), 6.5, 0.)),
                layer(3, pill(pos2(143., 35.), vec2(22., 14.), 7., 0.)),
            ],
            // Sage: a planted dome rising from the floor with a leaf and seed.
            vec![
                wave(
                    1,
                    [74., 86.],
                    &[
                        C([87., 74.], [85., 53.], [93., 36.]),
                        C([103., 15.], [125., 9.], [143., 15.]),
                        C([160., 20.], [167., 42.], [172., 48.]),
                        L([172., 86.]),
                    ],
                ),
                layer(2, pill(pos2(130., 52.), vec2(28., 53.), 14., 32.)),
                layer(3, disk(132., 48., 8.)),
            ],
            // Teal: a corner portal opening onto the label field.
            vec![
                wave(
                    2,
                    [75., -12.],
                    &[
                        C([74., 22.], [83., 43.], [106., 52.]),
                        C([129., 61.], [128., 75.], [123., 87.]),
                        L([174., 87.]),
                        L([174., -12.]),
                    ],
                ),
                layer(1, arch(pos2(129., 23.), vec2(48., 35.), 90.)),
                layer(3, disk(144., 56., 10.)),
            ],
            // Rose: an orbital disc with an off-center ring and satellite.
            vec![
                layer(1, disk(123., 10., 59.)),
                layer(3, disk(131., 27., 27.)),
                layer(2, disk(126., 23., 13.)),
            ],
            // Terracotta: a diagonal buttress with a recessed pointed arch.
            vec![
                wave(
                    2,
                    [49., -10.],
                    &[
                        L([58., 13.]),
                        C([63., 25.], [79., 30.], [93., 38.]),
                        L([135., 66.]),
                        C([145., 73.], [151., 79.], [153., 85.]),
                        L([174., 85.]),
                        L([174., -10.]),
                    ],
                ),
                layer(1, arch(pos2(132., 21.), vec2(45., 58.), -33.)),
                layer(3, rounded_poly(pos2(132., 20.), 10., 4, 0.)),
            ],
            // Lavender: a broad cloud with a floating hexagon and lozenge.
            vec![
                layer(2, radial_wave(pos2(126., 25.), 47., 7., 4, 32.)),
                layer(1, rounded_poly(pos2(114., 22.), 20., 6, 17.)),
                layer(3, pill(pos2(148., 38.), vec2(20., 13.), 6.5, -24.)),
            ],
        ]
    })
}

pub(super) fn palette_mesh(size: Vec2, index: usize, tones: [Color32; 4]) -> Mesh {
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let clip = rounded_rect(rect, [20.0; 4]);
    let mut mesh = Mesh::default();
    for wave in &palette_waves()[index] {
        mesh.append(wave.shape.mesh(
            |p| pos2(p.x * size.x / 160.0, p.y * size.y / 76.0),
            &clip,
            unorm_tint(tones[wave.tone], wave.opacity),
        ));
    }
    mesh
}

fn soft_burst(center: Pos2, outer: f32, inner: f32, tips: usize, deg: f32) -> Polygon {
    let vertices: Vec<_> = (0..2 * tips)
        .map(|i| {
            let angle = deg.to_radians() + PI * i as f32 / tips as f32;
            center + Vec2::angled(angle) * if i % 2 == 0 { outer } else { inner }
        })
        .collect();
    Polygon::fan(rounded_vertices(&vertices, 0.28), center)
}

fn rounded_poly(center: Pos2, radius: f32, sides: usize, deg: f32) -> Polygon {
    let vertices: Vec<_> = (0..sides)
        .map(|i| center + Vec2::angled(deg.to_radians() + TAU * i as f32 / sides as f32) * radius)
        .collect();
    Polygon::fan(rounded_vertices(&vertices, 0.28), center)
}

fn pill(center: Pos2, size: Vec2, radius: f32, deg: f32) -> Polygon {
    let boundary = rounded_rect(Rect::from_center_size(center, size), [radius; 4]);
    Polygon::fan(
        boundary
            .into_iter()
            .map(|p| rotate(p, center, deg))
            .collect(),
        center,
    )
}

fn semi(center: Pos2, radius: f32, deg: f32) -> Polygon {
    let start = deg.to_radians() - PI;
    Polygon::sector(arc(center, radius, start, PI, 40).collect(), center)
}

fn arch(center: Pos2, size: Vec2, deg: f32) -> Polygon {
    let rect = Rect::from_center_size(center, size);
    let r = size.x * 0.5;
    let arch_center = pos2(center.x, rect.top() + r);
    let mut points: Vec<_> = arc(arch_center, r, -PI, PI, 36).collect();
    points.extend([rect.right_bottom(), rect.left_bottom()]);
    Polygon::fan(
        points.into_iter().map(|p| rotate(p, center, deg)).collect(),
        center,
    )
}

fn leaf(min: Pos2, max: Pos2, radii: [f32; 4]) -> Polygon {
    let rect = Rect::from_min_max(min, max);
    Polygon::fan(rounded_rect(rect, radii), rect.center())
}

// Tone slots map directly to 6 distinct real M3E tonal layers per scheme:
// 0 = surface_container_lowest (card base / cutout),
// 1 = primary_container, 2 = secondary_container, 3 = tertiary_container,
// 4 = primary, 5 = tertiary.
fn collages() -> &'static [Vec<(Polygon, usize)>; 9] {
    static COLLAGES: OnceLock<[Vec<(Polygon, usize)>; 9]> = OnceLock::new();
    COLLAGES.get_or_init(|| {
        let radial = |x, y, r, amp, lobes, deg| radial_wave(pos2(x, y), r, amp, lobes, deg);
        let burst = |x, y, outer, inner, tips, deg| soft_burst(pos2(x, y), outer, inner, tips, deg);
        let poly = |x, y, r, sides, deg| rounded_poly(pos2(x, y), r, sides, deg);
        let round = |x, y, w, h, r, deg| {
            pill(pos2(x + w * 0.5, y + h * 0.5), vec2(w, h), r, deg)
        };
        let half = |x, y, r, deg| semi(pos2(x, y), r, deg);
        let circle = |x, y, r| radial(x, y, r, 0.0, 1, 0.0);
        [
            // 0: Expressive
            vec![
                (radial(235., -5., 39., 5., 6, 5.), 3),
                (radial(244., 46., 56., 7.5, 8, 12.), 2),
                (radial(176., 22., 36., 6.5, 4, 24.), 1),
                (half(124., 2., 36., 165.), 3),
                (round(176., 46., 66., 28., 14., -22.), 5),
                (circle(176., 22., 13.), 0),
                (circle(216., 22., 11.), 4),
            ],
            // 1: Vibrant
            vec![
                (burst(221., -10., 54., 39., 5, 16.), 5),
                (radial(252., 8., 72., 8., 14, 0.), 1),
                (poly(186., 36., 38., 5, -18.), 3),
                (poly(128., 14., 30., 6, 14.), 2),
                (poly(230., 74., 34., 4, 45.), 5),
                (burst(154., 58., 20., 12., 5, 22.), 4),
            ],
            // 2: Tonal Spot
            vec![
                (half(230., -10., 63., 180.), 3),
                (circle(244., 44., 62.), 2),
                (circle(196., 26., 42.), 1),
                (circle(142., 16., 30.), 3),
                (circle(208., 66., 32.), 5),
                (circle(196., 26., 18.), 4),
                (circle(142., 16., 11.), 0),
            ],
            // 3: Fidelity
            vec![
                (round(192., -43., 82., 70., 29., 18.), 3),
                (radial(244., 46., 54., 4.8, 8, 22.), 2),
                (round(112., 14., 66., 26., 13., 24.), 3),
                (poly(122., 10., 28., 4, 45.), 1),
                (radial(160., 48., 22., 5., 4, 22.), 5),
                (poly(194., 32., 34., 4, 45.), 1),
                (circle(194., 32., 15.), 4),
                (circle(224., 72., 22.), 5),
                (circle(194., 32., 6.5), 0),
            ],
            // 4: Content
            vec![
                (arch(pos2(232., -8.), vec2(84., 64.), 154.), 2),
                (
                    leaf(pos2(150., 22.), pos2(268., 94.), [32., 32., 0., 32.]),
                    2,
                ),
                (radial(226., 26., 34., 5., 6, 15.), 1),
                (
                    leaf(pos2(98., -8.), pos2(188., 48.), [24., 0., 24., 24.]),
                    3,
                ),
                (circle(178., 54., 20.), 5),
                (circle(226., 26., 14.), 4),
                (circle(226., 26., 7.), 0),
            ],
            // 5: Rainbow
            vec![
                (half(234., 88., 125., -16.), 1),
                (half(234., 88., 88., -16.), 2),
                (half(234., 88., 64., -16.), 3),
                (half(234., 88., 42., -16.), 4),
                (radial(124., 14., 28., 6., 6, 10.), 5),
                (radial(234., 88., 22., 4., 8, 0.), 5),
            ],
            // 6: Fruit Salad
            vec![
                (radial(224., -6., 42., 6., 5, 24.), 2),
                (radial(248., 50., 54., 6., 10, 6.), 1),
                (half(114., 6., 36., 156.), 3),
                (radial(146., 34., 22., 5.5, 4, 22.), 2),
                (circle(184., 18., 26.), 4),
                (round(162., 50., 68., 24., 12., 20.), 5),
                (poly(236., 16., 26., 3, -18.), 4),
                (circle(216., 44., 15.), 3),
                (burst(184., 18., 9., 5., 4, 0.), 0),
            ],
            // 7: Neutral
            vec![
                (round(180., -36., 93., 61., 25., -10.), 3),
                (arch(pos2(244., 52.), vec2(62., 92.), -12.), 2),
                (radial(188., 36., 36., 3.2, 12, 0.), 1),
                (half(124., 2., 36., 162.), 3),
                (radial(218., 72., 26., 4.5, 4, 20.), 5),
                (circle(154., 34., 17.), 4),
                (circle(188., 36., 9.), 0),
            ],
            // 8: Monochrome
            vec![
                (arch(pos2(232., -13.), vec2(82., 66.), 148.), 1),
                (round(196., -18., 80., 80., 18., 24.), 2),
                (round(142., 10., 62., 62., 16., 45.), 1),
                (round(168., 34., 72., 24., 12., -30.), 5),
                (circle(114., 12., 26.), 3),
                (circle(176., 42., 10.), 4),
            ],
        ]
    })
}

/// Returns 6 distinct real tonal layers for each M3E color scheme swatch preview:
/// `[surface_container_lowest, primary_container, secondary_container, tertiary_container, primary, tertiary]`
/// (with stepped grayscale roles for `Monochrome`).
pub(super) fn scheme_swatch_tones(scheme: M3eColorScheme, pal: &M3ePalette) -> [Color32; 6] {
    match scheme {
        M3eColorScheme::Monochrome => [
            pal.surface_container_lowest,
            pal.surface_container_high,
            pal.surface_container_highest,
            pal.outline,
            pal.primary,
            pal.on_surface,
        ],
        _ => [
            pal.surface_container_lowest,
            pal.primary_container,
            pal.secondary_container,
            pal.tertiary_container,
            pal.primary,
            pal.tertiary,
        ],
    }
}

/// Clamps collage artwork scale to both card width and height so graphic clusters remain
/// anchored on the right without left-overflow colliding with scheme labels.
#[inline]
pub(super) fn scheme_swatch_scale(size: Vec2) -> f32 {
    (size.x / 260.0).min(size.y / 88.0)
}

pub(super) fn scheme_mesh(size: Vec2, index: usize, tones: [Color32; 6]) -> Mesh {
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let clip = rounded_rect(rect, [22.0; 4]);
    let scale = scheme_swatch_scale(size);
    let left = size.x - 260.0 * scale;
    let mut mesh = Mesh::default();
    for (shape, tone) in &collages()[index % M3eColorScheme::ALL.len()] {
        mesh.append(shape.mesh(
            |p| pos2(left + p.x * scale, p.y * size.y / 88.0),
            &clip,
            tones[*tone],
        ));
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::m3e::art_geometry::AA_FEATHER_PX;

    fn assert_triangulated(mesh: &Mesh) {
        assert!(mesh.is_valid() && !mesh.indices.is_empty());
        assert!(mesh.vertices.iter().all(|v| v.pos.is_finite()));
        assert!(
            mesh.vertices.iter().any(|v| v.color == Color32::TRANSPARENT),
            "expected AA feather skirt vertices"
        );
        assert!(mesh.triangles().all(|[a, b, c]| {
            let a = mesh.vertices[a as usize].pos;
            let b = mesh.vertices[b as usize].pos;
            let c = mesh.vertices[c as usize].pos;
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            area >= -0.01
        }));
    }

    #[test]
    fn concave_radial_wave_soft_burst_and_topographic_waves_triangulate() {
        for shape in [
            radial_wave(pos2(0., 0.), 30., 9., 8, 12.),
            soft_burst(pos2(0., 0.), 30., 12., 5, 22.),
        ] {
            assert_triangulated(&shape.mesh(|p| p, &[], Color32::WHITE));
        }
        let card = Rect::from_min_size(Pos2::ZERO, vec2(111., 54.));
        for (i, waves) in palette_waves().iter().enumerate() {
            for wave in waves {
                assert_triangulated(&wave.shape.mesh(|p| p, &[], Color32::WHITE));
            }
            let clipped = palette_mesh(card.size(), i, [Color32::WHITE; 4]);
            assert_triangulated(&clipped);
            assert!(clipped.vertices.iter().all(|v| {
                let sdf = super::super::shapes::rounded_rect_sdf_per_corner(
                    card,
                    egui::CornerRadius::same(20),
                    v.pos,
                );
                if v.color == Color32::TRANSPARENT {
                    sdf <= AA_FEATHER_PX * 2.0 + 0.05
                } else {
                    sdf <= 0.01
                }
            }));
        }
    }

    fn solid_tone_at(mesh: &Mesh, point: Pos2) -> Option<Color32> {
        mesh.triangles()
            .filter_map(|indices| {
                let [a, b, c] = indices.map(|i| mesh.vertices[i as usize]);
                if a.color != b.color || b.color != c.color || a.color == Color32::TRANSPARENT {
                    return None;
                }
                let side = |start: Pos2, end: Pos2, point: Pos2| {
                    let edge = end - start;
                    let offset = point - start;
                    edge.x * offset.y - edge.y * offset.x
                };
                (side(a.pos, b.pos, c.pos) > 1e-4
                    && [
                        side(a.pos, b.pos, point),
                        side(b.pos, c.pos, point),
                        side(c.pos, a.pos, point),
                    ]
                    .into_iter()
                    .all(|cross| cross >= -1e-4))
                .then_some(a.color)
            })
            .last()
    }

    fn outline_edges(mesh: &Mesh) -> Vec<[Pos2; 2]> {
        // The mixed AA triangles expose exactly one solid edge per outline segment.
        mesh.triangles()
            .filter_map(|indices| {
                let vertices = indices.map(|i| mesh.vertices[i as usize]);
                let solid = vertices.map(|v| v.color != Color32::TRANSPARENT);
                match solid {
                    [true, true, false] => Some([vertices[0].pos, vertices[1].pos]),
                    [true, false, true] => Some([vertices[0].pos, vertices[2].pos]),
                    [false, true, true] => Some([vertices[1].pos, vertices[2].pos]),
                    _ => None,
                }
            })
            .collect()
    }

    fn edge_distance([a, b]: [Pos2; 2], [c, d]: [Pos2; 2]) -> f32 {
        let cross = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
        let ab = b - a;
        let cd = d - c;
        let determinant = cross(ab, cd);
        if determinant.abs() > 1e-6 {
            let t = cross(c - a, cd) / determinant;
            let u = cross(c - a, ab) / determinant;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                return 0.0;
            }
        }
        let distance = |p: Pos2, start: Pos2, edge: Vec2| {
            let t = ((p - start).dot(edge) / edge.length_sq()).clamp(0.0, 1.0);
            p.distance(start + t * edge)
        };
        [
            distance(a, c, cd),
            distance(b, c, cd),
            distance(c, a, ab),
            distance(d, a, ab),
        ]
        .into_iter()
        .fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn palette_layouts_are_opaque_distinct_and_keep_the_label_field_clear() {
        let size = vec2(160., 76.);
        let tones = [32, 96, 160, 224].map(Color32::from_gray);
        let mut signatures: Vec<Vec<usize>> = Vec::new();
        let mut defects = Vec::new();
        let card = Rect::from_min_size(Pos2::ZERO, size);
        for (i, waves) in palette_waves().iter().enumerate() {
            assert!(waves.len() >= 3);
            assert!(waves.iter().all(|wave| wave.opacity == 1.0));
            let layers: Vec<_> = waves
                .iter()
                .map(|wave| wave.shape.mesh(|p| p, &[], tones[wave.tone]))
                .collect();
            let edges: Vec<_> = layers.iter().map(outline_edges).collect();
            let mesh = palette_mesh(size, i, tones);
            let mut signature = Vec::new();
            let mut areas = [0; 4];
            for y in 0..19 {
                for x in 0..40 {
                    let p = pos2(2. + x as f32 * 4., 2. + y as f32 * 4.);
                    if super::super::shapes::rounded_rect_sdf_per_corner(
                        card,
                        egui::CornerRadius::same(20),
                        p,
                    ) <= 0.0
                    {
                        let tone = solid_tone_at(&mesh, p).unwrap_or(tones[0]);
                        let slot = tones.iter().position(|&color| color == tone).unwrap();
                        areas[slot] += 1;
                        signature.push(slot);
                    }
                }
            }
            if areas[0] < 180 || areas[1..].iter().any(|&area| area < 6) {
                defects.push(format!("palette {i} coverage: {areas:?}"));
            }
            for (j, other) in signatures.iter().enumerate() {
                let different = other.iter().zip(&signature).filter(|(a, b)| a != b).count();
                if different * 12 < signature.len() {
                    defects.push(format!(
                        "palette {i} repeats palette {j} ({different} samples differ)"
                    ));
                }
            }
            signatures.push(signature);

            for (a, outline) in edges.iter().enumerate() {
                assert!(!outline.is_empty());
                for (b, other) in edges.iter().enumerate().skip(a + 1) {
                    let gap = outline
                        .iter()
                        .flat_map(|&e| other.iter().map(move |&f| edge_distance(e, f)))
                        .fold(f32::INFINITY, f32::min);
                    if gap < 2.25 {
                        defects.push(format!("palette {i} layer {a}/{b} boundary gap {gap:.2}"));
                    }
                }
            }
            for (j, edge) in edges.iter().enumerate().skip(1) {
                if edge
                    .iter()
                    .any(|[p, _]| solid_tone_at(&layers[0], *p).is_none())
                {
                    defects.push(format!("palette {i} layer {j} extends outside its host"));
                }
            }
            for y in [48., 56., 62., 68.] {
                for x in [18., 34., 50., 66.] {
                    if solid_tone_at(&mesh, pos2(x, y)).is_some() {
                        defects.push(format!("palette {i} covers label at ({x}, {y})"));
                    }
                }
            }
        }
        assert!(defects.is_empty(), "{}", defects.join("\n"));
    }

    #[test]
    fn scheme_collages_clamp_scale_and_use_six_distinct_tonal_layers_across_all_schemes() {
        use std::collections::HashSet;
        use bong::config::M3eContrast;
        let seed = [110, 92, 224];
        for size in [vec2(112., 76.), vec2(140., 80.), vec2(156., 80.), vec2(260., 88.)] {
            let scale = scheme_swatch_scale(size);
            assert!(
                scale <= (size.x / 260.0).min(size.y / 88.0) + 1e-6,
                "scale {scale} exceeded min(w/260, h/88) for {size:?}"
            );
            assert!(
                size.x - 260.0 * scale >= -1e-4,
                "offset.x must stay non-negative (no left overflow) for {size:?}"
            );
            let card = Rect::from_min_size(Pos2::ZERO, size);
            for (i, &scheme) in M3eColorScheme::ALL.iter().enumerate() {
                let pal = super::super::color::generate_palette(
                    seed,
                    scheme,
                    M3eContrast::Standard,
                    true,
                );
                let tones = scheme_swatch_tones(scheme, &pal);
                let unique: HashSet<Color32> = tones.into_iter().collect();
                assert_eq!(
                    unique.len(),
                    6,
                    "{scheme:?} must expose 6 distinct real tonal layers, got {tones:?}"
                );
                let mesh = scheme_mesh(size, i, tones);
                assert_triangulated(&mesh);
                let ceiling = (60..94).any(|x| {
                    solid_tone_at(&mesh, pos2(x as f32 * size.x / 100.0, 0.05))
                        .is_some_and(|tone| tone != tones[0])
                });
                assert!(
                    ceiling,
                    "{scheme:?} misses the upper-right ceiling at {size:?}"
                );
                for y in [0.70, 0.82, 0.89] {
                    for x in [0.14, 0.25, 0.36] {
                        assert_eq!(
                            solid_tone_at(&mesh, pos2(x * size.x, y * size.y)),
                            None,
                            "{scheme:?} covers the bottom-left label at {size:?}",
                        );
                    }
                }
                let mut covered = 0;
                for y in [0.11, 0.18, 0.25] {
                    for x in [0.78, 0.83, 0.88, 0.93] {
                        if solid_tone_at(&mesh, pos2(x * size.x, y * size.y))
                            .is_some_and(|tone| tone != tones[0])
                        {
                            covered += 1;
                        }
                    }
                }
                assert!(covered >= 9, "{scheme:?} leaves the upper-right band empty at {size:?}: {covered}/12");
                assert!(mesh.vertices.iter().all(|v| {
                    let sdf = super::super::shapes::rounded_rect_sdf_per_corner(
                        card,
                        egui::CornerRadius::same(22),
                        v.pos,
                    );
                    if v.color == Color32::TRANSPARENT {
                        sdf <= AA_FEATHER_PX * 2.0 + 0.05
                    } else {
                        sdf <= 0.01
                    }
                }));
            }
        }
        // Rainbow (index 5) sweeps across the lower-center without any straight diagonal knife-cut.
        let pal = super::super::color::generate_palette(
            seed,
            M3eColorScheme::Rainbow,
            M3eContrast::Standard,
            true,
        );
        let rainbow = scheme_mesh(
            vec2(260., 88.),
            5,
            scheme_swatch_tones(M3eColorScheme::Rainbow, &pal),
        );
        assert!(
            rainbow
                .vertices
                .iter()
                .any(|v| v.color != Color32::TRANSPARENT && v.pos.x < 145.0 && v.pos.y > 70.0),
            "Rainbow arcs should not be sliced by a diagonal half-plane cut"
        );
    }
}
