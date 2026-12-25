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
        let accent = |shape| PaletteWave {
            shape,
            tone: 3,
            opacity: 1.0,
        };
        // The dark field carries the label. Each opaque band either clears the edges
        // completely or extends past them, and the accents sit inside a single field.
        [
            // Indigo: low vault and inset lozenge.
            vec![
                wave(
                    1,
                    [-8., 46.],
                    &[
                        C([37., 44.], [51., 13.], [91., 13.]),
                        C([120., 13.], [137., 33.], [168., 26.]),
                        L([168., -12.]),
                        L([-8., -12.]),
                    ],
                ),
                accent(pill(pos2(114., 48.), vec2(52., 23.), 11.5, -14.)),
            ],
            // Emerald: upright scalloped pier.
            vec![
                wave(
                    2,
                    [94., -8.],
                    &[
                        C([94., 15.], [78., 21.], [80., 33.]),
                        C([82., 46.], [107., 47.], [106., 62.]),
                        C([106., 71.], [102., 78.], [98., 84.]),
                        L([168., 84.]),
                        L([168., -8.]),
                    ],
                ),
                accent(arch(pos2(129., 35.), vec2(24., 42.), 0.)),
            ],
            // Coral: diagonal sweep across the upper edge.
            vec![
                wave(
                    1,
                    [-8., 40.],
                    &[
                        C([32., 41.], [60., 34.], [89., 20.]),
                        C([116., 6.], [140., 2.], [168., 3.]),
                        L([168., -8.]),
                        L([-8., -8.]),
                    ],
                ),
                accent(pill(pos2(118., 44.), vec2(49., 22.), 11., -28.)),
            ],
            // Ocean Blue: rising wave with a rounded inlet.
            vec![
                wave(
                    2,
                    [126., -8.],
                    &[
                        C([141., 16.], [92., 21.], [86., 38.]),
                        C([80., 54.], [95., 65.], [82., 84.]),
                        L([168., 84.]),
                        L([168., -8.]),
                    ],
                ),
                accent(radial_wave(pos2(126., 50.), 18., 2., 5, 12.)),
            ],
            // Honey: repeated arches with a descending cap.
            vec![
                wave(
                    1,
                    [-8., 22.],
                    &[
                        C([13., 21.], [22., 7.], [40., 11.]),
                        C([63., 16.], [61., 34.], [84., 34.]),
                        C([110., 34.], [108., 14.], [132., 19.]),
                        C([144., 21.], [154., 29.], [168., 30.]),
                        L([168., -8.]),
                        L([-8., -8.]),
                    ],
                ),
                accent(arch(pos2(123., 52.), vec2(31., 39.), 90.)),
            ],
            // Monochrome: stepped cornice with rounded transitions.
            vec![
                wave(
                    1,
                    [-8., 16.],
                    &[
                        L([55., 16.]),
                        C([69., 16.], [67., 27.], [82., 27.]),
                        L([101., 27.]),
                        C([119., 27.], [114., 47.], [133., 47.]),
                        L([168., 47.]),
                        L([168., -8.]),
                        L([-8., -8.]),
                    ],
                ),
                accent(pill(pos2(128., 15.), vec2(48., 20.), 10., 0.)),
            ],
            // Sage: a planted dome rising from the lower-right edge.
            vec![
                wave(
                    1,
                    [67., 84.],
                    &[
                        C([74., 70.], [80., 68.], [84., 46.]),
                        C([88., 18.], [103., 7.], [125., 7.]),
                        C([149., 7.], [161., 23.], [168., 37.]),
                        L([168., 84.]),
                    ],
                ),
                accent(pill(pos2(124., 39.), vec2(26., 41.), 13., -24.)),
            ],
            // Teal: concave vault opening to the right.
            vec![
                wave(
                    2,
                    [63., -8.],
                    &[
                        C([76., 11.], [113., 7.], [113., 29.]),
                        C([113., 50.], [83., 55.], [97., 84.]),
                        L([168., 84.]),
                        L([168., -8.]),
                    ],
                ),
                accent(pill(pos2(136., 41.), vec2(25., 37.), 12.5, 28.)),
            ],
            // Rose: folded canopy and a circular inlay.
            vec![
                wave(
                    1,
                    [-8., 16.],
                    &[
                        C([24., 14.], [51., 13.], [68., 28.]),
                        C([90., 49.], [108., 52.], [128., 43.]),
                        C([146., 36.], [154., 19.], [168., 19.]),
                        L([168., -8.]),
                        L([-8., -8.]),
                    ],
                ),
                accent(radial_wave(pos2(112., 23.), 18., 0., 1, 0.)),
            ],
            // Terracotta: sloping buttress with a broad rounded turn.
            vec![
                wave(
                    2,
                    [73., -8.],
                    &[
                        L([73., 18.]),
                        C([73., 31.], [80., 38.], [94., 45.]),
                        L([119., 57.]),
                        C([134., 64.], [144., 73.], [143., 84.]),
                        L([168., 84.]),
                        L([168., -8.]),
                    ],
                ),
                accent(pill(pos2(124., 24.), vec2(44., 22.), 11., 26.)),
            ],
            // Lavender: an eccentric upper-right arch.
            vec![
                wave(
                    1,
                    [48., -8.],
                    &[
                        C([63., 0.], [63., 25.], [84., 39.]),
                        C([105., 55.], [140., 58.], [168., 53.]),
                        L([168., -8.]),
                    ],
                ),
                accent(rounded_poly(pos2(125., 24.), 21., 6, 17.)),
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
                (half(229., -28., 63., 180.), 3),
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
    let offset = vec2(size.x - 260.0 * scale, (size.y - 88.0 * scale) * 0.5);
    let mut mesh = Mesh::default();
    for (shape, tone) in &collages()[index % M3eColorScheme::ALL.len()] {
        mesh.append(shape.mesh(|p| p * scale + offset, &clip, tones[*tone]));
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
                let side = |start: Pos2, end: Pos2| {
                    let edge = end - start;
                    let offset = point - start;
                    edge.x * offset.y - edge.y * offset.x
                };
                [side(a.pos, b.pos), side(b.pos, c.pos), side(c.pos, a.pos)]
                    .into_iter()
                    .all(|cross| cross >= 0.0)
                    .then_some(a.color)
            })
            .last()
    }

    #[test]
    fn palette_layouts_are_opaque_distinct_and_keep_the_label_field_clear() {
        assert_eq!(palette_waves().len(), 11);
        let size = vec2(160., 76.);
        let tones = [32, 96, 160, 224].map(Color32::from_gray);
        let mut signatures = std::collections::HashSet::new();
        for (i, waves) in palette_waves().iter().enumerate() {
            assert!(waves.iter().all(|wave| wave.opacity == 1.0));
            let mesh = palette_mesh(size, i, tones);
            let mut signature = Vec::new();
            let mut areas = [0usize; 4];
            let card = Rect::from_min_size(Pos2::ZERO, size);
            for y in 0..19 {
                for x in 0..40 {
                    let p = pos2(2. + x as f32 * 4., 2. + y as f32 * 4.);
                    let sdf = super::super::shapes::rounded_rect_sdf_per_corner(
                        card,
                        egui::CornerRadius::same(20),
                        p,
                    );
                    if sdf <= 0.0 {
                        let tone = solid_tone_at(&mesh, p).unwrap_or(tones[0]);
                        let slot = tones.iter().position(|&color| color == tone).unwrap();
                        areas[slot] += 1;
                        signature.push(slot);
                    }
                }
            }
            let total = signature.len() as f32;
            let coverage =
                [areas[0], areas[1] + areas[2], areas[3]].map(|area| area as f32 / total);
            for (ratio, range) in coverage
                .into_iter()
                .zip([0.53..=0.68, 0.23..=0.36, 0.055..=0.13])
            {
                assert!(
                    range.contains(&ratio),
                    "palette {i} field/band/accent: {coverage:?}"
                );
            }
            assert!(
                signatures.insert(signature),
                "duplicate palette pattern {i}"
            );

            for y in [56., 62., 68.] {
                for x in [18., 34., 50., 66.] {
                    assert_eq!(
                        solid_tone_at(&mesh, pos2(x, y)),
                        None,
                        "palette {i} covers label"
                    );
                }
            }
        }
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
