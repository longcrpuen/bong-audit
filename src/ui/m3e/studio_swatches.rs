use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use bong::config::M3eColorScheme;
use egui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2};

use crate::ui::color::unorm_tint;

use super::art_geometry::{
    arc, radial_wave, rotate, rounded_rect, rounded_vertices, sample_path,
    PathSegment::{Cubic as C, Line as L},
    Polygon,
};

#[derive(Default)]
pub(super) struct SwatchMesh {
    key: Option<(Vec2, [Color32; 4])>,
    local: Mesh,
}

impl SwatchMesh {
    pub(super) fn paint(
        &mut self,
        painter: &Painter,
        rect: Rect,
        tones: [Color32; 4],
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

fn wave(
    tone: usize,
    opacity: f32,
    start: [f32; 2],
    segments: &[super::art_geometry::PathSegment],
) -> PaletteWave {
    PaletteWave {
        shape: Polygon::new(sample_path(start, segments)),
        tone,
        opacity,
    }
}

fn palette_waves() -> &'static [Vec<PaletteWave>; 6] {
    static WAVES: OnceLock<[Vec<PaletteWave>; 6]> = OnceLock::new();
    WAVES.get_or_init(|| {
        [
            // Indigo
            vec![
                wave(
                    1,
                    1.0,
                    [0., 48.],
                    &[
                        C([28., 24.], [44., 58.], [74., 34.]),
                        C([100., 14.], [118., 44.], [160., 26.]),
                        L([160., 76.]),
                        L([0., 76.]),
                    ],
                ),
                wave(
                    2,
                    1.0,
                    [62., 0.],
                    &[
                        C([82., 22.], [64., 46.], [94., 54.]),
                        C([122., 62.], [132., 34.], [160., 42.]),
                        L([160., 0.]),
                    ],
                ),
                wave(
                    3,
                    1.0,
                    [112., 0.],
                    &[C([116., 28.], [138., 34.], [160., 30.]), L([160., 0.])],
                ),
            ],
            // Emerald
            vec![
                wave(
                    1,
                    1.0,
                    [0., 26.],
                    &[
                        C([36., 42.], [54., 10.], [92., 30.]),
                        C([124., 46.], [138., 20.], [160., 36.]),
                        L([160., 76.]),
                        L([0., 76.]),
                    ],
                ),
                wave(
                    2,
                    0.55,
                    [0., 0.],
                    &[
                        L([76., 0.]),
                        C([66., 28.], [96., 42.], [74., 76.]),
                        L([0., 76.]),
                    ],
                ),
                wave(
                    2,
                    1.0,
                    [88., 0.],
                    &[
                        L([160., 0.]),
                        L([160., 52.]),
                        C([132., 58.], [122., 28.], [96., 34.]),
                        C([78., 38.], [82., 12.], [88., 0.]),
                    ],
                ),
                wave(
                    3,
                    1.0,
                    [120., 48.],
                    &[
                        C([134., 36.], [148., 40.], [160., 32.]),
                        L([160., 76.]),
                        L([112., 76.]),
                    ],
                ),
            ],
            // Coral
            vec![
                wave(
                    1,
                    1.0,
                    [0., 56.],
                    &[
                        C([24., 30.], [56., 64.], [88., 36.]),
                        C([116., 12.], [136., 42.], [160., 22.]),
                        L([160., 76.]),
                        L([0., 76.]),
                    ],
                ),
                wave(
                    2,
                    1.0,
                    [52., 0.],
                    &[
                        C([74., 20.], [56., 50.], [96., 46.]),
                        C([126., 42.], [136., 16.], [160., 24.]),
                        L([160., 0.]),
                    ],
                ),
                wave(
                    3,
                    1.0,
                    [0., 0.],
                    &[L([48., 0.]), C([42., 26.], [24., 38.], [0., 34.])],
                ),
            ],
            // Ocean
            vec![
                wave(
                    1,
                    1.0,
                    [0., 38.],
                    &[
                        C([32., 16.], [58., 52.], [96., 26.]),
                        C([128., 6.], [144., 34.], [160., 18.]),
                        L([160., 76.]),
                        L([0., 76.]),
                    ],
                ),
                wave(
                    2,
                    1.0,
                    [74., 76.],
                    &[
                        C([84., 46.], [112., 48.], [124., 24.]),
                        C([134., 4.], [148., 14.], [160., 8.]),
                        L([160., 76.]),
                    ],
                ),
                wave(
                    3,
                    1.0,
                    [122., 0.],
                    &[
                        L([160., 0.]),
                        L([160., 30.]),
                        C([138., 32.], [126., 18.], [122., 0.]),
                    ],
                ),
            ],
            // Sunset / Amber
            vec![
                wave(
                    1,
                    1.0,
                    [0., 44.],
                    &[
                        C([30., 62.], [52., 18.], [88., 38.]),
                        C([118., 54.], [136., 24.], [160., 40.]),
                        L([160., 76.]),
                        L([0., 76.]),
                    ],
                ),
                wave(
                    2,
                    1.0,
                    [68., 0.],
                    &[
                        L([160., 0.]),
                        L([160., 46.]),
                        C([132., 30.], [116., 58.], [88., 42.]),
                        C([66., 30.], [78., 12.], [68., 0.]),
                    ],
                ),
                wave(
                    3,
                    1.0,
                    [118., 0.],
                    &[
                        L([160., 0.]),
                        L([160., 26.]),
                        C([138., 34.], [126., 16.], [118., 0.]),
                    ],
                ),
            ],
            // Mono
            vec![
                wave(
                    1,
                    1.0,
                    [0., 50.],
                    &[
                        C([34., 26.], [58., 58.], [92., 32.]),
                        C([120., 12.], [138., 44.], [160., 28.]),
                        L([160., 76.]),
                        L([0., 76.]),
                    ],
                ),
                wave(
                    2,
                    1.0,
                    [76., 0.],
                    &[
                        L([160., 0.]),
                        L([160., 48.]),
                        C([134., 56.], [122., 26.], [96., 38.]),
                        C([76., 46.], [82., 16.], [76., 0.]),
                    ],
                ),
                wave(
                    3,
                    1.0,
                    [124., 0.],
                    &[
                        L([160., 0.]),
                        L([160., 24.]),
                        C([140., 28.], [130., 14.], [124., 0.]),
                    ],
                ),
            ],
        ]
    })
}

pub(super) fn palette_mesh(size: Vec2, index: usize, tones: [Color32; 4]) -> Mesh {
    let waves = palette_waves();
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let clip = rounded_rect(rect, [20.0; 4]);
    let mut mesh = Mesh::default();
    for wave in &waves[index % waves.len()] {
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

// Tone slots are background, primary, secondary, tertiary, followed by scheme-specific accents.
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
            vec![
                (radial(244., 46., 56., 7.5, 8, 12.), 2),
                (radial(176., 22., 36., 6.5, 4, 24.), 1),
                (half(124., 2., 36., 165.), 3),
                (round(176., 46., 66., 28., 14., -22.), 3),
                (circle(176., 22., 13.), 0),
                (circle(216., 22., 11.), 1),
            ],
            vec![
                (radial(252., 8., 72., 8., 14, 0.), 1),
                (poly(186., 36., 38., 5, -18.), 3),
                (poly(128., 14., 30., 6, 14.), 2),
                (poly(230., 74., 34., 4, 45.), 2),
                (burst(154., 58., 20., 12., 5, 22.), 1),
            ],
            vec![
                (circle(244., 44., 62.), 2),
                (circle(196., 26., 42.), 1),
                (circle(142., 16., 30.), 3),
                (circle(208., 66., 32.), 3),
                (circle(196., 26., 18.), 2),
                (circle(142., 16., 11.), 0),
            ],
            vec![
                (radial(244., 46., 54., 4.8, 8, 22.), 2),
                (round(112., 14., 66., 26., 13., 24.), 2),
                (poly(122., 10., 28., 4, 45.), 1),
                (radial(160., 48., 22., 5., 4, 22.), 3),
                (poly(194., 32., 34., 4, 45.), 1),
                (circle(194., 32., 15.), 3),
                (circle(224., 72., 22.), 4),
                (circle(194., 32., 6.5), 0),
            ],
            vec![
                (
                    leaf(pos2(150., 22.), pos2(268., 94.), [32., 32., 0., 32.]),
                    2,
                ),
                (radial(226., 26., 34., 5., 6, 15.), 1),
                (
                    leaf(pos2(98., -8.), pos2(188., 48.), [24., 0., 24., 24.]),
                    3,
                ),
                (circle(178., 54., 20.), 4),
                (circle(226., 26., 10.), 0),
            ],
            vec![
                (half(234., 88., 112., -16.), 1),
                (half(234., 88., 88., -16.), 2),
                (half(234., 88., 64., -16.), 3),
                (half(234., 88., 42., -16.), 4),
                (radial(124., 14., 28., 6., 6, 10.), 4),
                (radial(234., 88., 22., 4., 8, 0.), 5),
            ],
            vec![
                (radial(248., 50., 54., 6., 10, 6.), 1),
                (half(114., 6., 36., 156.), 4),
                (radial(146., 34., 22., 5.5, 4, 22.), 2),
                (circle(184., 18., 26.), 3),
                (round(162., 50., 68., 24., 12., 20.), 4),
                (poly(236., 16., 26., 3, -18.), 5),
                (circle(216., 44., 15.), 6),
                (burst(184., 18., 9., 5., 4, 0.), 5),
            ],
            vec![
                (arch(pos2(244., 52.), vec2(62., 92.), -12.), 2),
                (radial(188., 36., 36., 3.2, 12, 0.), 1),
                (half(124., 2., 36., 162.), 3),
                (radial(218., 72., 26., 4.5, 4, 20.), 3),
                (circle(154., 34., 17.), 4),
                (circle(188., 36., 9.), 0),
            ],
            vec![
                (round(196., -18., 80., 80., 18., 24.), 2),
                (round(142., 10., 62., 62., 16., 45.), 1),
                (round(168., 34., 72., 24., 12., -30.), 5),
                (circle(114., 12., 26.), 3),
                (circle(176., 42., 10.), 4),
            ],
        ]
    })
}

pub(super) fn scheme_mesh(
    size: Vec2,
    index: usize,
    [bg, primary, secondary, tertiary]: [Color32; 4],
) -> Mesh {
    let rgb = Color32::from_rgb;
    let tones = match M3eColorScheme::ALL[index] {
        M3eColorScheme::Rainbow => [
            bg,
            rgb(108, 153, 247),
            rgb(120, 220, 181),
            rgb(253, 207, 103),
            rgb(247, 128, 120),
            Color32::WHITE,
            tertiary,
        ],
        M3eColorScheme::FruitSalad => [
            bg,
            primary,
            secondary,
            rgb(216, 123, 189),
            rgb(190, 223, 115),
            rgb(255, 192, 86),
            rgb(255, 169, 137),
        ],
        M3eColorScheme::Content => [
            bg,
            primary,
            secondary,
            tertiary,
            rgb(153, 222, 190),
            primary,
            secondary,
        ],
        M3eColorScheme::Neutral => [
            bg,
            primary,
            secondary,
            tertiary,
            rgb(166, 157, 148),
            primary,
            secondary,
        ],
        M3eColorScheme::Monochrome => [
            bg,
            primary,
            secondary,
            tertiary,
            Color32::BLACK,
            Color32::WHITE,
            secondary,
        ],
        _ => [
            bg,
            primary,
            secondary,
            tertiary,
            rgb(246, 199, 104),
            primary,
            secondary,
        ],
    };
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let clip = rounded_rect(rect, [22.0; 4]);
    let scale = size.y / 88.0;
    let offset = vec2(size.x - 260.0 * scale, 0.0);
    let mut mesh = Mesh::default();
    for (shape, tone) in &collages()[index] {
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

    #[test]
    fn scheme_collages_clip_only_to_rounded_rect_without_diagonal_cut() {
        for size in [vec2(156., 80.), vec2(260., 88.)] {
            let card = Rect::from_min_size(Pos2::ZERO, size);
            for i in 0..9 {
                let mesh = scheme_mesh(size, i, [Color32::WHITE; 4]);
                assert_triangulated(&mesh);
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
        let rainbow = scheme_mesh(vec2(260., 88.), 5, [Color32::WHITE; 4]);
        assert!(
            rainbow
                .vertices
                .iter()
                .any(|v| v.color != Color32::TRANSPARENT && v.pos.x < 145.0 && v.pos.y > 70.0),
            "Rainbow arcs should not be sliced by a diagonal half-plane cut"
        );
    }
}
