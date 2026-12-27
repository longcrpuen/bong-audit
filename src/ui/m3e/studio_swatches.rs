use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

use bong::config::{M3eColorPreset, M3eColorScheme};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2, pos2, vec2};

use crate::ui::artwork::{oklch_to_color, rgb_to_oklch};
use crate::ui::color::{mix_rgb, unorm_tint};

use super::art_geometry::{
    PathSegment::{Cubic as C, Line as L},
    Polygon, arc, radial_wave, rotate, rounded_rect, rounded_vertices, sample_path,
};
use super::color::{M3ePalette, contrast_ratio};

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
    shapes: Vec<Polygon>,
    tone: usize,
    opacity: f32,
}

fn outline(points: &[[f32; 2]]) -> Polygon {
    Polygon::new(points.iter().map(|&[x, y]| pos2(x, y)).collect())
}

fn panel(x: f32, y: f32, right: f32, bottom: f32) -> Polygon {
    outline(&[[x, y], [right, y], [right, bottom], [x, bottom]])
}

fn quarter(x: f32, y: f32, radius: f32, start: f32) -> Polygon {
    let center = pos2(x, y);
    Polygon::sector(arc(center, radius, start, FRAC_PI_2, 24).collect(), center)
}

fn quarter_band(x: f32, y: f32, radius: f32, inner: f32, start: f32) -> Polygon {
    let center = pos2(x, y);
    Polygon::new(
        arc(center, radius, start, FRAC_PI_2, 24)
            .chain(arc(center, inner, start + FRAC_PI_2, -FRAC_PI_2, 24))
            .collect(),
    )
}

fn emerald_elbow(radius: f32, inner: f32) -> Polygon {
    let center = pos2(49., 45.);
    Polygon::new(
        arc(center, radius, -FRAC_PI_2, FRAC_PI_2, 24)
            .chain([pos2(center.x + radius, 84.), pos2(center.x + inner, 84.)])
            .chain(arc(center, inner, 0., -FRAC_PI_2, 24))
            .collect(),
    )
}

fn arch_band(x: f32, spring: f32, bottom: f32, radius: f32, inner: f32) -> Polygon {
    let center = pos2(x, spring);
    Polygon::new(
        [pos2(x - radius, bottom)]
            .into_iter()
            .chain(arc(center, radius, -PI, PI, 36))
            .chain([pos2(x + radius, bottom), pos2(x + inner, bottom)])
            .chain(arc(center, inner, 0., -PI, 36))
            .chain([pos2(x - inner, bottom)])
            .collect(),
    )
}

fn scallop_band(x: f32, y: f32, width: f32, depth: f32, top: f32) -> Polygon {
    let half = width * 0.5;
    Polygon::new(sample_path(
        [x, top],
        &[
            L([x + width, top]),
            L([x + width, y]),
            // Trace back along the two lobes.
            C(
                [x + width - half * 0.28, y + depth],
                [x + half * 1.28, y + depth],
                [x + half, y],
            ),
            C(
                [x + half * 0.72, y + depth],
                [x + half * 0.28, y + depth],
                [x, y],
            ),
        ],
    ))
}

fn coral_ribbon(y: f32) -> Polygon {
    Polygon::new(sample_path(
        [78., y],
        &[
            L([119., y]),
            C([123., y], [126., y + 2.], [130., y + 6.]),
            C([136., y + 13.], [140., y + 13.], [147., y + 6.]),
            C([151., y + 2.], [154., y], [164., y]),
            L([164., y + 10.]),
            C([154., y + 10.], [151., y + 12.], [147., y + 16.]),
            C([140., y + 23.], [136., y + 23.], [130., y + 16.]),
            C([126., y + 12.], [123., y + 10.], [119., y + 10.]),
            L([78., y + 10.]),
        ],
    ))
}

fn offset_rail(y: f32, x: f32, elbow: f32, width: f32) -> Polygon {
    outline(&[
        [x, y],
        [elbow, y],
        [elbow + 12., y - 10.],
        [168., y - 10.],
        [168., y + width - 10.],
        [elbow + 15., y + width - 10.],
        [elbow + 3., y + width],
        [x + 10., y + width],
    ])
}

fn stepped_rail(x: f32, y: f32, elbow: f32, width: f32) -> Polygon {
    outline(&[
        [x, y],
        [elbow, y],
        [elbow + 11., y + 10.],
        [168., y + 10.],
        [168., y + width + 10.],
        [elbow + 7., y + width + 10.],
        [elbow - 4., y + width],
        [x, y + width],
    ])
}

fn palette_waves() -> &'static [Vec<PaletteWave>; 11] {
    static WAVES: OnceLock<[Vec<PaletteWave>; 11]> = OnceLock::new();
    WAVES.get_or_init(|| {
        let layers = |shapes: [Vec<Polygon>; 4]| {
            shapes
                .into_iter()
                .enumerate()
                .map(|(i, shapes)| PaletteWave {
                    shapes,
                    tone: i + 1,
                    opacity: 1.0,
                })
                .collect()
        };
        [
            // Indigo: a stepped cornice above staggered rectilinear brackets.
            layers([
                vec![
                    panel(39., -4., 80., 11.),
                    panel(80., 33., 89., 80.),
                    panel(114., 9., 166., 38.),
                    panel(105., 58., 153., 67.),
                ],
                vec![
                    panel(39., 9., 80., 19.),
                    panel(49., 18., 80., 29.),
                    panel(90., 47., 150., 56.),
                    panel(90., 49., 100., 80.),
                    panel(129., 37., 140., 70.),
                ],
                vec![
                    panel(59., 28., 80., 38.),
                    panel(115., 19., 166., 28.),
                    panel(99., 56., 120., 66.),
                    panel(130., 66., 166., 80.),
                ],
                vec![
                    outline(&[
                        [90., -4.],
                        [100., -4.],
                        [100., 19.],
                        [110., 19.],
                        [110., -4.],
                        [120., -4.],
                        [120., 38.],
                        [110., 38.],
                        [110., 28.],
                        [90., 28.],
                    ]),
                    panel(140., 57., 166., 80.),
                ],
            ]),
            // Emerald: a quarter-turn stair, horizontal treads and a grounded sector.
            layers([
                vec![
                    emerald_elbow(37., 29.),
                    panel(80., -4., 100., 67.),
                    panel(100., 9., 165., 18.),
                    panel(80., 66., 100., 80.),
                ],
                vec![
                    panel(90., -4., 100., 38.),
                    panel(100., -4., 110., 27.),
                    panel(78., 46., 111., 56.),
                    panel(78., 56., 104., 66.),
                    outline(&[[120., 18.], [165., 18.], [165., 29.], [132., 29.]]),
                ],
                vec![
                    panel(78., 37., 130., 47.),
                    panel(108., -4., 120., 19.),
                    outline(&[[120., 28.], [165., 28.], [165., 38.], [132., 38.]]),
                ],
                vec![emerald_elbow(46., 37.), quarter(160., 76., 29., PI)],
            ]),
            // Coral: scalloped ceramic courses against an offset S ribbon and stair.
            layers([
                vec![
                    scallop_band(39., 34., 41., 9., -3.),
                    stepped_rail(79., 37., 95., 12.),
                ],
                vec![
                    scallop_band(39., 25., 41., 9., -4.),
                    coral_ribbon(18.),
                    stepped_rail(79., 46., 95., 11.),
                    panel(119., 49., 166., 59.),
                ],
                vec![
                    scallop_band(39., 15., 41., 9., -5.),
                    coral_ribbon(9.),
                    stepped_rail(79., 48., 93., 10.),
                ],
                vec![
                    scallop_band(39., 5., 41., 9., -5.),
                    coral_ribbon(26.),
                    panel(120., 66., 166., 80.),
                ],
            ]),
            // Ocean Blue: three angular currents above a wave and rising piers.
            layers([
                vec![
                    outline(&[[51., -4.], [80., -4.], [80., 10.], [60., 10.]]),
                    offset_rail(28., 39., 124., 10.),
                    panel(117., 57., 128., 80.),
                ],
                vec![
                    panel(79., 9., 120., 20.),
                    offset_rail(19., 44., 125., 10.),
                    panel(129., 46., 141., 80.),
                ],
                vec![
                    quarter_band(80., 76., 30., 20., -FRAC_PI_2),
                    panel(140., 37., 151., 80.),
                    panel(80., 27., 120., 37.),
                ],
                vec![
                    quarter_band(80., 76., 40., 30., -FRAC_PI_2),
                    outline(&[[47., 9.], [80., 9.], [80., 19.], [56., 19.]]),
                    panel(151., 37., 165., 80.),
                ],
            ]),
            // Honey: a staircase meets a thick round-headed arcade and a woven base.
            layers([
                vec![
                    panel(29., -3., 80., 9.),
                    panel(80., 18., 91., 80.),
                    panel(109., -4., 120., 39.),
                    panel(110., 47., 166., 80.),
                ],
                vec![
                    panel(36., 9., 81., 19.),
                    panel(90., 9., 102., 76.),
                    panel(80., 55., 110., 80.),
                    panel(127., 38., 139., 71.),
                ],
                vec![
                    panel(43., 19., 81., 29.),
                    panel(100., -4., 110., 57.),
                    panel(80., 38., 105., 57.),
                    arch(pos2(140., 19.), vec2(40., 38.), 0.),
                ],
                vec![
                    panel(50., 29., 80., 38.),
                    arch(pos2(140., 23.5), vec2(21., 29.), 0.),
                    outline(&[[120., 48.], [130., 48.], [130., 57.], [119., 57.]]),
                    outline(&[
                        [140., 48.],
                        [164., 48.],
                        [164., 81.],
                        [120., 81.],
                        [120., 66.],
                        [150., 66.],
                        [150., 57.],
                        [140., 57.],
                    ]),
                ],
            ]),
            // Monochrome: asymmetric steelwork with offset steps and a square joint.
            layers([
                vec![
                    panel(39., -3., 81., 9.),
                    panel(39., 9., 81., 19.),
                    panel(49., 19., 81., 29.),
                    panel(60., 29., 81., 38.),
                    panel(90., 46., 126., 57.),
                ],
                vec![
                    panel(90., -4., 100., 38.),
                    panel(80., 37., 90., 80.),
                    panel(120., 18., 164., 28.),
                ],
                vec![
                    panel(60., 8., 80., 18.),
                    panel(60., 19., 80., 28.),
                    panel(70., 29., 80., 38.),
                    panel(100., -4., 110., 38.),
                ],
                vec![
                    panel(60., -3., 80., 8.),
                    panel(110., -4., 120., 38.),
                    panel(140., -4., 150., 18.),
                    panel(120., 38., 165., 47.),
                    panel(120., 39., 130., 80.),
                    panel(140., 57., 166., 80.),
                ],
            ]),
            // Sage: ribbed culms, an inset arch and a clipped stone plinth.
            layers([
                vec![
                    panel(110., 9., 165., 19.),
                    panel(80., 37., 90., 47.),
                    panel(80., 47., 100., 57.),
                    panel(120., 37., 140., 57.),
                ],
                vec![
                    arch(pos2(60., 22.), vec2(26., 32.), 0.),
                    pill(pos2(85., 19.), vec2(10., 38.), 5., 0.),
                    pill(pos2(95., 19.), vec2(10., 38.), 5., 0.),
                    panel(115., 28., 166., 38.),
                ],
                vec![
                    pill(pos2(105., 19.), vec2(10., 38.), 5., 0.),
                    panel(80., 57., 110., 67.),
                    panel(115., 19., 165., 28.),
                ],
                vec![
                    arch_band(60., 20., 38., 20., 12.),
                    pill(pos2(115., 19.), vec2(10., 38.), 5., 0.),
                    panel(80., 67., 120., 81.),
                    outline(&[
                        [130., 57.],
                        [140., 47.],
                        [166., 47.],
                        [166., 81.],
                        [130., 81.],
                    ]),
                ],
            ]),
            // Teal: offset right angles, a return pipe and stepped fill at the foot.
            layers([
                vec![
                    outline(&[
                        [39., -4.],
                        [50., -4.],
                        [50., 28.],
                        [80., 28.],
                        [80., 38.],
                        [39., 38.],
                    ]),
                    outline(&[
                        [90., -4.],
                        [100., -4.],
                        [100., 28.],
                        [119., 28.],
                        [119., 38.],
                        [90., 38.],
                    ]),
                    quarter_band(80., 76., 38., 27., -FRAC_PI_2),
                    panel(120., 37., 165., 80.),
                ],
                vec![
                    outline(&[
                        [100., -4.],
                        [110., -4.],
                        [110., 19.],
                        [166., 19.],
                        [166., 29.],
                        [100., 29.],
                    ]),
                    panel(120., 47., 166., 80.),
                ],
                vec![
                    outline(&[
                        [50., -4.],
                        [60., -4.],
                        [60., 19.],
                        [80., 19.],
                        [80., 28.],
                        [50., 28.],
                    ]),
                    outline(&[
                        [130., 9.],
                        [165., 9.],
                        [165., 19.],
                        [140., 19.],
                        [140., 38.],
                        [130., 38.],
                    ]),
                    quarter_band(80., 76., 27., 17., -FRAC_PI_2),
                    panel(130., 47., 166., 79.),
                ],
                vec![
                    panel(110., -4., 120., 19.),
                    panel(110., 29., 120., 38.),
                    quarter(80., 76., 16., -FRAC_PI_2),
                    panel(120., 66., 166., 80.),
                    panel(140., 57., 166., 80.),
                ],
            ]),
            // Rose: folded strips over woven scallops and a rising gate.
            layers([
                vec![
                    outline(&[[39., -3.], [49., 5.], [49., 38.], [39., 29.]]),
                    outline(&[[59., -3.], [69., 5.], [69., 38.], [59., 29.]]),
                    panel(79., 28., 121., 39.),
                    panel(119., 9., 165., 20.),
                    scallop_band(79., 43., 41., 10., 81.),
                    arch(pos2(140., 69.), vec2(40., 42.), 0.),
                ],
                vec![
                    panel(79., 19., 165., 29.),
                    panel(119., 18., 165., 29.),
                    scallop_band(79., 51., 41., 10., 81.),
                ],
                vec![
                    outline(&[[49., -3.], [59., 5.], [59., 38.], [49., 29.]]),
                    panel(79., 9., 110., 19.),
                    scallop_band(79., 60., 41., 10., 81.),
                    arch(pos2(140., 72.), vec2(22., 37.), 0.),
                ],
                vec![
                    outline(&[[69., -3.], [79., 5.], [79., 38.], [69., 29.]]),
                    panel(79., -3., 99., 9.),
                    panel(119., 29., 166., 38.),
                    scallop_band(79., 69., 41., 8., 81.),
                    arch_band(140., 58., 80., 20., 10.),
                ],
            ]),
            // Terracotta: alternating bent rails threaded through a crossbeam.
            layers([
                vec![
                    stepped_rail(39., -4., 52., 12.),
                    stepped_rail(39., 18., 52., 10.),
                    panel(80., 38., 90., 80.),
                    panel(110., 9., 166., 19.),
                ],
                vec![
                    panel(89., 38., 100., 80.),
                    panel(89., 47., 131., 57.),
                    panel(120., 9., 166., 19.),
                ],
                vec![
                    panel(100., -4., 110., 80.),
                    panel(79., 19., 166., 29.),
                    panel(90., 48., 130., 57.),
                ],
                vec![
                    stepped_rail(39., 9., 53., 9.),
                    panel(110., 38., 120., 80.),
                    panel(120., 29., 166., 38.),
                    quarter(160., 76., 28., PI),
                ],
            ]),
            // Lavender: a hanging quadrant balanced by ascending keys and a doorway.
            layers([
                vec![
                    quarter_band(39., 0., 31., 20., 0.),
                    panel(79., 28., 89., 38.),
                    panel(120., 18., 165., 28.),
                    outline(&[[79., 47.], [89., 47.], [100., 57.], [79., 57.]]),
                ],
                vec![
                    panel(89., 19., 99., 38.),
                    panel(109., -4., 120., 39.),
                    panel(120., 19., 165., 28.),
                    panel(79., 57., 125., 66.),
                ],
                vec![
                    panel(99., 9., 109., 38.),
                    panel(120., 9., 166., 18.),
                    panel(79., 66., 123., 80.),
                ],
                vec![
                    quarter_band(39., 0., 40., 31., 0.),
                    panel(120., 38., 166., 48.),
                    arch_band(140., 58., 80., 20., 10.),
                ],
            ]),
        ]
    })
}

const PALETTE_SIZE: Vec2 = vec2(160., 76.);
const SCHEME_SIZE: Vec2 = vec2(440., 220.);
const PALETTE_RADIUS: f32 = 20.;
const SCHEME_RADIUS: f32 = 22.;
pub(super) const SCHEME_LABEL_FRACTION: f32 = 0.43;

fn swatch_transform(size: Vec2, design: Vec2) -> impl Fn(Pos2) -> Pos2 {
    let scale = (size.x / design.x).min(size.y / design.y);
    let origin = pos2(size.x - design.x * scale, 0.);
    move |p| origin + p.to_vec2() * scale
}

pub(super) fn palette_mesh(size: Vec2, index: usize, tones: [Color32; 5]) -> Mesh {
    let clip = rounded_rect(Rect::from_min_size(Pos2::ZERO, size), [PALETTE_RADIUS; 4]);
    let map = swatch_transform(size, PALETTE_SIZE);
    let mut mesh = Mesh::default();
    for wave in &palette_waves()[index] {
        for shape in &wave.shapes {
            mesh.append(shape.mesh(&map, &clip, unorm_tint(tones[wave.tone], wave.opacity)));
        }
    }
    mesh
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

fn circle(center: Pos2, radius: f32) -> Polygon {
    Polygon::fan(arc(center, radius, 0., TAU, 48).collect(), center)
}

fn sector(center: Pos2, radius: f32, start: f32, sweep: f32) -> Polygon {
    Polygon::sector(arc(center, radius, start, sweep, 36).collect(), center)
}

fn quad_seg(p0: [f32; 2], ctrl: [f32; 2], p2: [f32; 2]) -> super::art_geometry::PathSegment {
    let c1 = [
        p0[0] + (2.0 / 3.0) * (ctrl[0] - p0[0]),
        p0[1] + (2.0 / 3.0) * (ctrl[1] - p0[1]),
    ];
    let c2 = [
        p2[0] + (2.0 / 3.0) * (ctrl[0] - p2[0]),
        p2[1] + (2.0 / 3.0) * (ctrl[1] - p2[1]),
    ];
    C(c1, c2, p2)
}

fn scale_poly(poly: Vec<Pos2>, sx: f32, sy: f32) -> Polygon {
    Polygon::new(poly.into_iter().map(|p| pos2(p.x * sx, p.y * sy)).collect())
}

fn scale_sector(center: Pos2, radius: f32, start: f32, sweep: f32, sx: f32, sy: f32) -> Polygon {
    let pts: Vec<Pos2> = arc(center, radius, start, sweep, 36)
        .map(|p| pos2(p.x * sx, p.y * sy))
        .collect();
    Polygon::sector(pts, pos2(center.x * sx, center.y * sy))
}

// Exact 1:1 M3E Color Scheme compositions in `SCHEME_SIZE = (440.0, 220.0)` coordinate space.

fn expressive_scheme() -> Vec<(Polygon, usize)> {
    let center = pos2(356., 102.);
    vec![
        (
            Polygon::new(sample_path(
                [225., -10.],
                &[quad_seg([225., -10.], [255., 128.], [450., 185.]), L([450., -10.])],
            )),
            2,
        ),
        (radial_wave(center, 104., 14., 12, 8.), 4),
        (radial_wave(center, 54., 14., 4, 22.), 5),
        (circle(center, 18.), 0),
    ]
}

fn vibrant_scheme() -> Vec<(Polygon, usize)> {
    vec![
        (
            Polygon::new(sample_path(
                [218., 228.],
                &[
                    C([254., 118.], [308., 134.], [344., -8.]),
                    L([450., -8.]),
                    L([450., 228.]),
                ],
            )),
            1,
        ),
        (
            Polygon::new(sample_path(
                [262., 228.],
                &[
                    C([296., 122.], [346., 138.], [384., -8.]),
                    L([450., -8.]),
                    L([450., 228.]),
                ],
            )),
            4,
        ),
        (
            Polygon::new(sample_path(
                [314., 228.],
                &[
                    C([344., 134.], [386., 146.], [424., -8.]),
                    L([450., -8.]),
                    L([450., 228.]),
                ],
            )),
            5,
        ),
        (
            Polygon::new(sample_path(
                [368., 228.],
                &[C([392., 158.], [418., 164.], [450., 56.]), L([450., 228.])],
            )),
            3,
        ),
    ]
}

fn tonal_spot_scheme() -> Vec<(Polygon, usize)> {
    let center = pos2(352., 70.);
    vec![
        (circle(center, 126.), 1),
        (circle(center, 88.), 3),
        (circle(center, 52.), 4),
        (circle(center, 20.), 5),
    ]
}

fn rotated_rounded_square(center: Pos2, side: f32, rx: f32) -> Polygon {
    let half_diag = side * std::f32::consts::FRAC_1_SQRT_2;
    let vertices = [
        pos2(center.x, center.y - half_diag),
        pos2(center.x + half_diag, center.y),
        pos2(center.x, center.y + half_diag),
        pos2(center.x - half_diag, center.y),
    ];
    Polygon::fan(rounded_vertices(&vertices, (rx / side).clamp(0.0, 0.5)), center)
}

fn fidelity_scheme() -> Vec<(Polygon, usize)> {
    let center = pos2(352., 108.);
    vec![
        (rotated_rounded_square(center, 216., 44.), 4),
        (rotated_rounded_square(center, 120., 28.), 3),
        (rotated_rounded_square(center, 52., 14.), 5),
    ]
}

fn content_scheme() -> Vec<(Polygon, usize)> {
    vec![
        (circle(pos2(412., 18.), 206.), 1),
        (circle(pos2(424., 4.), 158.), 3),
        (circle(pos2(434., -8.), 112.), 4),
        (circle(pos2(442., -16.), 64.), 5),
    ]
}

fn rainbow_scheme() -> Vec<(Polygon, usize)> {
    vec![
        (arch(pos2(348., 118.), vec2(224., 240.), 0.), 4),
        (arch(pos2(348., 134.), vec2(158., 206.), 0.), 3),
        (arch(pos2(348., 150.), vec2(92., 172.), 0.), 5),
        (arch(pos2(348., 168.), vec2(36., 130.), 0.), 0),
    ]
}

fn fruit_salad_scheme() -> Vec<(Polygon, usize)> {
    // Exact 12-shape vertex-kissing collage scaled by (1.128, 1.25) from 390×176 base.
    const SX: f32 = 1.128;
    const SY: f32 = 1.25;
    let petal = sample_path(
        [279., 91.],
        &[
            C([310., 111.], [308., 155.], [279., 176.]),
            C([249., 155.], [248., 111.], [279., 91.]),
        ],
    );
    let pill_pts: Vec<Pos2> = rounded_rect(
        Rect::from_center_size(pos2(325., 111.), vec2(28., 39.)),
        [14.; 4],
    )
    .into_iter()
    .map(|p| rotate(p, pos2(325., 111.), 43.))
    .collect();
    let wave_pts: Vec<Pos2> = {
        let lobes = 9usize;
        let steps = (lobes * 16).max(96);
        (0..steps)
            .map(|i| {
                let t = TAU * i as f32 / steps as f32;
                let r = 39. + 3.6 * (lobes as f32 * t).cos();
                let p = pos2(345., 50.) + Vec2::angled(t + (-90.0_f32).to_radians()) * r;
                pos2(p.x * SX, p.y * SY)
            })
            .collect()
    };
    vec![
        (
            scale_poly(arc(pos2(104., 22.), 36., 0., TAU, 48).collect(), SX, SY),
            1,
        ),
        (scale_sector(pos2(178., 60.), 45., 3. * PI / 4., PI, SX, SY), 1),
        (scale_sector(pos2(178., 60.), 38., 3. * PI / 4., PI, SX, SY), 4),
        (scale_sector(pos2(178., 60.), 31., 3. * PI / 4., PI, SX, SY), 2),
        (scale_sector(pos2(258., 48.), 48., PI / 4., PI, SX, SY), 2),
        (scale_sector(pos2(291., 20.), 44., FRAC_PI_2, FRAC_PI_2, SX, SY), 5),
        (Polygon::new(wave_pts), 3),
        (scale_sector(pos2(188., 88.), 24., PI, PI, SX, SY), 2),
        (scale_sector(pos2(188., 112.), 24., -FRAC_PI_2, PI, SX, SY), 5),
        (scale_sector(pos2(211., 132.), 45., -FRAC_PI_2, FRAC_PI_2, SX, SY), 1),
        (scale_sector(pos2(256., 132.), 45., FRAC_PI_2, FRAC_PI_2, SX, SY), 3),
        (scale_poly(petal, SX, SY), 5),
        (scale_poly(pill_pts, SX, SY), 1),
        (scale_sector(pos2(331., 118.), 54., -PI / 4., PI, SX, SY), 1),
        (scale_sector(pos2(331., 118.), 47., -PI / 4., PI, SX, SY), 4),
        (scale_sector(pos2(331., 118.), 41., -PI / 4., PI, SX, SY), 3),
    ]
}

fn neutral_scheme() -> Vec<(Polygon, usize)> {
    vec![
        (circle(pos2(358., 64.), 46.), 4),
        (
            Polygon::new(sample_path(
                [200., 226.],
                &[quad_seg([200., 226.], [290., 110.], [448., 150.]), L([448., 226.])],
            )),
            2,
        ),
        (
            Polygon::new(sample_path(
                [260., 226.],
                &[quad_seg([260., 226.], [350., 144.], [448., 176.]), L([448., 226.])],
            )),
            3,
        ),
    ]
}

fn monochrome_scheme() -> Vec<(Polygon, usize)> {
    let center = pos2(336., 110.);
    vec![
        (panel(336., -10., 446., 230.), 2),
        (circle(center, 84.), 4),
        (sector(center, 84., -FRAC_PI_2, PI), 1),
        (circle(center, 34.), 5),
    ]
}

fn collages() -> &'static [Vec<(Polygon, usize)>; 9] {
    static COLLAGES: OnceLock<[Vec<(Polygon, usize)>; 9]> = OnceLock::new();
    COLLAGES.get_or_init(|| {
        [
            expressive_scheme(),
            vibrant_scheme(),
            tonal_spot_scheme(),
            fidelity_scheme(),
            content_scheme(),
            rainbow_scheme(),
            fruit_salad_scheme(),
            neutral_scheme(),
            monochrome_scheme(),
        ]
    })
}

pub(super) fn palette_swatch_tones(preset: M3eColorPreset, pal: &M3ePalette) -> [Color32; 5] {
    let (hue, base_lightness, max_chroma) = match preset {
        M3eColorPreset::Indigo => (275., 0.31, 0.26),
        M3eColorPreset::Emerald => (161., 0.35, 0.16),
        M3eColorPreset::Coral => (31., 0.44, 0.19),
        M3eColorPreset::OceanBlue => (226., 0.34, 0.16),
        M3eColorPreset::Honey => (77., 0.42, 0.18),
        M3eColorPreset::Monochrome => {
            return [
                pal.surface_container_low,
                pal.surface_container_highest,
                pal.outline,
                pal.primary,
                pal.on_surface,
            ];
        }
        M3eColorPreset::Sage => (143., 0.39, 0.057),
        M3eColorPreset::Teal => (200., 0.34, 0.15),
        M3eColorPreset::Rose => (4., 0.34, 0.17),
        M3eColorPreset::Terracotta => (42., 0.38, 0.15),
        M3eColorPreset::Lavender => (302., 0.34, 0.15),
    };
    let roles = [
        mix_rgb(pal.bg_base, pal.primary_container, 0.36),
        pal.primary_container,
        mix_rgb(pal.primary_container, pal.primary, 0.34),
        mix_rgb(pal.primary_container, pal.primary, 0.66),
        pal.primary,
    ];
    // Start from the M3E tonal roles and tune each hue family to the reference study.
    std::array::from_fn(|i| {
        let color = roles[i];
        let (lightness, chroma, _) = rgb_to_oklch(color.r(), color.g(), color.b());
        let floor = base_lightness + 0.08 * i as f32;
        let min_chroma = if i < 2 { max_chroma * 0.55 } else { 0.0 };
        oklch_to_color(
            lightness.max(floor),
            chroma.clamp(min_chroma, max_chroma),
            hue,
        )
    })
}

/// Anchors a scheme card's tinted base surface from its live container/surface tokens,
/// darkening only as needed for >= 7.0:1 white label legibility (never pitch-black).
fn tinted_scheme_base(source: Color32, monochrome: bool) -> Color32 {
    let (l, c, h) = rgb_to_oklch(source.r(), source.g(), source.b());
    let chroma = if monochrome { 0.0 } else { c };
    let mut lightness = l.clamp(0.30, 0.42);
    for _ in 0..16 {
        let candidate = oklch_to_color(lightness, chroma, h);
        if contrast_ratio(Color32::WHITE, candidate) >= 7.0 {
            return candidate;
        }
        lightness = (lightness - 0.015).max(0.22);
    }
    oklch_to_color(0.24, chroma, h)
}

fn scheme_tonal_roles(scheme: M3eColorScheme, pal: &M3ePalette) -> [Color32; 6] {
    let is_dark = contrast_ratio(Color32::WHITE, pal.surface) >= 4.5;
    match scheme {
        M3eColorScheme::Monochrome => {
            let base = tinted_scheme_base(pal.surface_container_high, true);
            if is_dark {
                [
                    base,
                    mix_rgb(base, pal.outline, 0.34),
                    mix_rgb(base, pal.outline, 0.68),
                    pal.outline,
                    pal.primary,
                    pal.on_surface,
                ]
            } else {
                [
                    base,
                    pal.outline,
                    mix_rgb(pal.outline, pal.surface_container_highest, 0.45),
                    pal.surface_container_highest,
                    pal.surface_container,
                    pal.surface_container_lowest,
                ]
            }
        }
        M3eColorScheme::Rainbow => {
            let base = tinted_scheme_base(pal.surface_container_high, true);
            [
                base,
                mix_rgb(pal.primary_container, pal.primary, 0.28),
                mix_rgb(pal.secondary_container, pal.secondary, 0.42),
                pal.secondary,
                pal.primary,
                pal.tertiary,
            ]
        }
        M3eColorScheme::Neutral => {
            let raw = if is_dark {
                mix_rgb(pal.surface_container_high, pal.primary_container, 0.45)
            } else {
                mix_rgb(pal.on_surface_variant, pal.primary_container, 0.28)
            };
            let base = tinted_scheme_base(raw, false);
            [
                base,
                mix_rgb(pal.primary_container, pal.primary, 0.28),
                mix_rgb(pal.secondary_container, pal.secondary, 0.42),
                pal.secondary,
                pal.primary,
                pal.tertiary,
            ]
        }
        _ => {
            let raw = if contrast_ratio(Color32::WHITE, pal.primary_container) >= 3.0 {
                mix_rgb(pal.primary_container, pal.surface_container_high, 0.20)
            } else {
                mix_rgb(pal.primary, pal.primary_container, 0.30)
            };
            let base = tinted_scheme_base(raw, false);
            [
                base,
                mix_rgb(pal.primary_container, pal.primary, 0.28),
                mix_rgb(pal.secondary_container, pal.secondary, 0.42),
                pal.secondary,
                pal.primary,
                pal.tertiary,
            ]
        }
    }
}

pub(super) fn scheme_swatch_tones(scheme: M3eColorScheme, pal: &M3ePalette) -> [Color32; 6] {
    scheme_tonal_roles(scheme, pal)
}

pub(super) fn scheme_label_ink(base: Color32) -> Color32 {
    if contrast_ratio(Color32::WHITE, base) >= contrast_ratio(Color32::BLACK, base) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

pub(super) fn scheme_mesh(size: Vec2, index: usize, tones: [Color32; 6]) -> Mesh {
    if size.x <= 0.0 || size.y <= 0.0 {
        return Mesh::default();
    }
    // Build at double scale with uniform square units anchored to the right edge so circles
    // and arches stay distortion-free while bleeding flush into the rounded card corners.
    let rect = Rect::from_min_size(Pos2::ZERO, size * 2.0);
    let clip = rounded_rect(rect, [SCHEME_RADIUS * 2.0; 4]);
    let scale = size.y / SCHEME_SIZE.y * 2.0;
    let origin = pos2(size.x * 2.0 - SCHEME_SIZE.x * scale, 0.0);
    let map = |p: Pos2| origin + p.to_vec2() * scale;
    let mut mesh = Mesh::default();
    for (shape, tone) in &collages()[index % M3eColorScheme::ALL.len()] {
        mesh.append(shape.mesh(map, &clip, tones[*tone]));
    }
    for vertex in &mut mesh.vertices {
        vertex.pos = (vertex.pos.to_vec2() * 0.5).to_pos2();
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::i18n::{m3e_color_preset_label, m3e_scheme_label};
    use crate::ui::m3e::art_geometry::AA_FEATHER_PX;
    use bong::config::{AppLanguage, DEFAULT_M3E_SEED, M3eContrast};
    use egui::{Align2, CornerRadius, Stroke, StrokeKind};
    use image::{Rgb, RgbImage};

    use super::super::color::{contrast_ratio, generate_palette, palette_for_preset};
    use super::super::settings::{PALETTE_PRESETS, swatch_label};

    fn side(a: Pos2, b: Pos2, p: Pos2) -> f32 {
        let edge = b - a;
        let offset = p - a;
        edge.x * offset.y - edge.y * offset.x
    }

    fn assert_triangulated(mesh: &Mesh) {
        assert!(mesh.is_valid() && !mesh.indices.is_empty());
        assert!(mesh.vertices.iter().all(|v| v.pos.is_finite()));
        assert!(
            mesh.vertices
                .iter()
                .any(|v| v.color == Color32::TRANSPARENT)
        );
        assert!(mesh.triangles().all(|triangle| {
            let [a, b, c] = triangle.map(|i| mesh.vertices[i as usize].pos);
            side(a, b, c) >= -0.01
        }));
    }

    fn card_sdf(size: Vec2, radius: f32, point: Pos2) -> f32 {
        super::super::shapes::rounded_rect_sdf_per_corner(
            Rect::from_min_size(Pos2::ZERO, size),
            CornerRadius::same(radius as u8),
            point,
        )
    }

    fn assert_clipped(mesh: &Mesh, size: Vec2, radius: f32) {
        assert_triangulated(mesh);
        assert!(mesh.vertices.iter().all(|v| {
            let tolerance = if v.color == Color32::TRANSPARENT {
                AA_FEATHER_PX * 2.0 + 0.05
            } else {
                0.01
            };
            card_sdf(size, radius, v.pos) <= tolerance
        }));
    }

    fn solid_tone_at(mesh: &Mesh, p: Pos2) -> Option<Color32> {
        mesh.indices.rchunks_exact(3).find_map(|triangle| {
            let a = mesh.vertices[triangle[0] as usize];
            let b = mesh.vertices[triangle[1] as usize];
            let c = mesh.vertices[triangle[2] as usize];
            (a.color == b.color
                && a.color == c.color
                && a.color.a() == 255
                && side(a.pos, b.pos, c.pos) > 0.0001
                && side(a.pos, b.pos, p) >= -0.0001
                && side(b.pos, c.pos, p) >= -0.0001
                && side(c.pos, a.pos, p) >= -0.0001)
                .then_some(a.color)
        })
    }

    #[test]
    fn palettes_have_four_opaque_overlapping_tones_and_a_clear_label_field() {
        let tones = [24, 70, 110, 160, 222].map(Color32::from_gray);
        let mut signatures = Vec::<Vec<Color32>>::new();
        for (i, waves) in palette_waves().iter().enumerate() {
            assert_eq!(waves.len(), 4);
            assert!(waves.iter().all(|wave| wave.opacity == 1.0));
            assert!(waves.iter().map(|wave| wave.shapes.len()).sum::<usize>() >= 10);
            for shape in waves.iter().flat_map(|wave| &wave.shapes) {
                assert_triangulated(&shape.mesh(|p| p, &[], Color32::WHITE));
            }
            let mesh = palette_mesh(PALETTE_SIZE, i, tones);
            assert_clipped(&mesh, PALETTE_SIZE, PALETTE_RADIUS);
            assert_clipped(
                &palette_mesh(vec2(111., 54.), i, tones),
                vec2(111., 54.),
                PALETTE_RADIUS,
            );

            let mut signature = Vec::new();
            let mut areas = [0; 5];
            for y in (2..76).step_by(4) {
                for x in (2..160).step_by(4) {
                    let p = pos2(x as f32, y as f32);
                    if card_sdf(PALETTE_SIZE, PALETTE_RADIUS, p) < 0.0 {
                        let tone = solid_tone_at(&mesh, p).unwrap_or(tones[0]);
                        let slot = tones.iter().position(|&color| color == tone).unwrap();
                        areas[slot] += 1;
                        signature.push(tone);
                        if p.x < 77. && p.y >= 51. {
                            assert_eq!(tone, tones[0], "palette {i} covers label at {p:?}");
                        }
                    }
                }
            }
            assert!(
                areas[0] >= 180 && areas[1..].iter().all(|&area| area >= 6),
                "palette {i}: {areas:?}"
            );
            for (j, other) in signatures.iter().enumerate() {
                let difference = other.iter().zip(&signature).filter(|(a, b)| a != b).count();
                assert!(
                    difference * 8 >= signature.len(),
                    "palettes {i} and {j} are too similar"
                );
            }
            signatures.push(signature);
        }
    }

    #[test]
    fn swatch_transform_preserves_square_units_and_the_top_right_anchor() {
        for design in [PALETTE_SIZE, SCHEME_SIZE] {
            for size in [
                vec2(112., 76.),
                vec2(140., 80.),
                vec2(156., 80.),
                vec2(260., 88.),
            ] {
                let map = swatch_transform(size, design);
                assert!(map(pos2(design.x, 0.)).distance(pos2(size.x, 0.)) < 0.001);
                let start = map(pos2(40., 10.));
                assert!(
                    (map(pos2(60., 10.)).distance(start) - map(pos2(40., 30.)).distance(start))
                        .abs()
                        < 0.001
                );
            }
        }
    }

    #[test]
    fn schemes_use_the_exact_live_tonal_roles() {
        for is_dark in [true, false] {
            for contrast in [M3eContrast::Standard, M3eContrast::High] {
                let for_seed = |preset: M3eColorPreset| {
                    M3eColorScheme::ALL.map(|scheme| {
                        let pal = generate_palette(preset.seed_rgb(), scheme, contrast, is_dark);
                        let tones = scheme_swatch_tones(scheme, &pal);
                        assert_eq!(tones, scheme_tonal_roles(scheme, &pal));
                        assert!(tones.into_iter().all(|tone| tone.a() == 255));
                        assert!(
                            contrast_ratio(Color32::WHITE, tones[0]) >= 7.0,
                            "{scheme:?} base {:?} contrast below 7:1",
                            tones[0]
                        );
                        // Real tinted scheme surface — never pitch black (#0a0f18 -> sum 49).
                        let rgb_sum = u16::from(tones[0].r())
                            + u16::from(tones[0].g())
                            + u16::from(tones[0].b());
                        assert!(
                            rgb_sum >= 90,
                            "{scheme:?} base {:?} is too dark / pitch black",
                            tones[0]
                        );
                        tones
                    })
                };
                let ocean = for_seed(M3eColorPreset::OceanBlue);
                for preset in [M3eColorPreset::Coral, M3eColorPreset::Sage, M3eColorPreset::Indigo] {
                    let other = for_seed(preset);
                    for (i, scheme) in M3eColorScheme::ALL.into_iter().enumerate() {
                        if scheme != M3eColorScheme::Monochrome {
                            assert_ne!(ocean[i], other[i], "{scheme:?} with {preset:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn scheme_collages_bleed_to_the_card_edge_and_leave_room_for_the_label() {
        for size in [vec2(148., 80.), vec2(156., 80.), vec2(180., 88.), SCHEME_SIZE] {
            for (i, &scheme) in M3eColorScheme::ALL.iter().enumerate() {
                let shapes = &collages()[i];
                assert!(shapes.len() >= 3, "{scheme:?} should have crisp modular composition");
                let used_tones: std::collections::HashSet<usize> =
                    shapes.iter().map(|(_, tone)| *tone).collect();
                assert!(
                    used_tones.len() >= 3,
                    "{scheme:?} must use at least 3 live tonal steps"
                );
                let pal = generate_palette(DEFAULT_M3E_SEED, scheme, M3eContrast::Standard, true);
                let tones = scheme_swatch_tones(scheme, &pal);
                let mesh = scheme_mesh(size, i, tones);
                assert_clipped(&mesh, size, SCHEME_RADIUS);
                let opaque: Vec<_> = mesh.vertices.iter().filter(|v| v.color.a() == 255).collect();
                assert!(opaque.iter().all(|v| tones.contains(&v.color)));
                let bleed_tol = if scheme == M3eColorScheme::FruitSalad {
                    4.0
                } else {
                    1.0
                };
                assert!(opaque.iter().any(|v| v.pos.x >= size.x - bleed_tol), "{scheme:?}");
                for y in [0.72, 0.80, 0.88].map(|fraction| size.y * fraction) {
                    let right = (size.x * SCHEME_LABEL_FRACTION).floor() as i32;
                    for x in 15..=right {
                        assert_eq!(solid_tone_at(&mesh, pos2(x as f32, y)), None, "{scheme:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn localized_swatch_labels_keep_their_optical_clearance() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            for lang in [AppLanguage::En, AppLanguage::Vi] {
                for size in [vec2(148., 80.), vec2(180., 88.)] {
                    let rect = Rect::from_min_size(Pos2::ZERO, size);
                    for (i, scheme) in M3eColorScheme::ALL.into_iter().enumerate() {
                        let name = m3e_scheme_label(lang, scheme);
                        let (pos, label) = swatch_label(&painter, rect, name, false);
                        let ink = label.mesh_bounds.translate(pos.to_vec2());
                        assert!(ink.left() >= 15. - 0.01, "{name}: {ink:?}");
                        assert!(ink.bottom() <= rect.bottom() - 12. + 0.01, "{name}: {ink:?}");
                        let tones = [24, 70, 110, 160, 200, 222].map(Color32::from_gray);
                        let mesh = scheme_mesh(size, i, tones);
                        let clearance = ink.expand2(vec2(3., 2.));
                        for y in clearance.top().ceil() as i32..=clearance.bottom().floor() as i32 {
                            for x in clearance.left().ceil() as i32..=clearance.right().floor() as i32 {
                                assert_eq!(
                                    solid_tone_at(&mesh, pos2(x as f32, y as f32)),
                                    None,
                                    "{name} covers its label at ({x}, {y})"
                                );
                            }
                        }
                    }
                }
                for size in [vec2(112., 54.), PALETTE_SIZE] {
                    let rect = Rect::from_min_size(Pos2::ZERO, size);
                    for preset in PALETTE_PRESETS {
                        let name = m3e_color_preset_label(lang, preset);
                        let (pos, label) = swatch_label(&painter, rect, name, true);
                        let ink = label.mesh_bounds.translate(pos.to_vec2());
                        assert!(ink.left() >= 14. - 0.01, "{name}: {ink:?}");
                        assert!(ink.bottom() <= rect.bottom() - 10. + 0.01, "{name}: {ink:?}");
                    }
                }
            }
        });
    }

    // Rasterize egui's premultiplied UNORM vertices, including the mesh edge
    // fringe. A half-open edge rule composites each shared edge once.
    fn rasterize(
        image: &mut RgbImage,
        mesh: &Mesh,
        clip: Rect,
        atlas_size: [usize; 2],
        atlas: &[Color32],
        scale: f32,
    ) {
        let edge_includes_zero = |a: Pos2, b: Pos2| a.y < b.y || (a.y == b.y && a.x > b.x);
        for triangle in mesh.triangles() {
            let [a, mut b, mut c] = triangle.map(|i| mesh.vertices[i as usize]);
            let area = side(a.pos, b.pos, c.pos);
            if area.abs() < 0.00001 {
                continue;
            }
            if area < 0.0 {
                std::mem::swap(&mut b, &mut c);
            }
            let bounds = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(clip);
            let xs = (bounds.left() * scale).floor().max(0.) as u32
                ..((bounds.right() * scale).ceil() as u32).min(image.width());
            let ys = (bounds.top() * scale).floor().max(0.) as u32
                ..((bounds.bottom() * scale).ceil() as u32).min(image.height());
            let edges = [(b.pos, c.pos), (c.pos, a.pos), (a.pos, b.pos)];
            let closed = edges.map(|(start, end)| edge_includes_zero(start, end));
            let vertices = [a, b, c];
            let colors = vertices.map(|v| v.color.to_array().map(f32::from));
            for y in ys {
                for x in xs.clone() {
                    let p = pos2((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
                    let sides = edges.map(|(start, end)| side(start, end, p));
                    if !clip.contains(p)
                        || sides
                            .iter()
                            .zip(closed)
                            .any(|(&s, closed)| s < 0.0 || (s == 0.0 && !closed))
                    {
                        continue;
                    }
                    let w = sides.map(|s| s / area.abs());
                    let uv = (0..3).fold(Vec2::ZERO, |uv, i| uv + vertices[i].uv.to_vec2() * w[i]);
                    let tx = ((uv.x * atlas_size[0] as f32) as usize).min(atlas_size[0] - 1);
                    let ty = ((uv.y * atlas_size[1] as f32) as usize).min(atlas_size[1] - 1);
                    let coverage = f32::from(atlas[ty * atlas_size[0] + tx].a()) / 255.;
                    let src: [f32; 4] = std::array::from_fn(|c| {
                        (colors[0][c] * w[0] + colors[1][c] * w[1] + colors[2][c] * w[2]) * coverage
                    });
                    let dst = image.get_pixel_mut(x, y);
                    *dst = Rgb(std::array::from_fn(|c| {
                        (src[c] + f32::from(dst[c]) * (1. - src[3] / 255.)).round() as u8
                    }));
                }
            }
        }
    }

    fn paint_preview_card(
        painter: &Painter,
        rect: Rect,
        radius: f32,
        base: Color32,
        mut mesh: Mesh,
        name: &str,
        palette_card: bool,
    ) {
        let rounding = CornerRadius::same(radius as u8);
        let (label, galley) = swatch_label(painter, rect, name, palette_card);
        let guide = galley
            .mesh_bounds
            .translate(label.to_vec2())
            .expand2(vec2(3., 2.));
        let local_guide = guide.translate(-rect.min.to_vec2());
        for y in local_guide.top().ceil() as i32..local_guide.bottom().floor() as i32 {
            for x in local_guide.left().ceil() as i32..local_guide.right().floor() as i32 {
                assert!(
                    solid_tone_at(&mesh, pos2(x as f32, y as f32)).is_none(),
                    "{name} covers its label zone at ({x}, {y}) in {local_guide:?}"
                );
            }
        }
        painter.rect_filled(rect, rounding, base);
        mesh.translate(rect.min.to_vec2());
        painter.with_clip_rect(rect).add(Shape::mesh(mesh));
        let outline = Stroke::new(0.65_f32, unorm_tint(Color32::WHITE, 0.22));
        painter.rect_stroke(rect, rounding, outline, StrokeKind::Inside);

        if palette_card {
            painter.rect_stroke(
                guide,
                2,
                Stroke::new(0.5_f32, unorm_tint(Color32::WHITE, 0.16)),
                StrokeKind::Inside,
            );
        }
        if palette_card {
            painter.galley(label, galley, Color32::WHITE);
        } else {
            painter.galley_with_override_text_color(label, galley, scheme_label_ink(base));
        }
    }

    #[test]
    #[ignore = "exports target/swatches_preview.png for visual inspection"]
    fn export_swatches_preview_png() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        const WIDTH: u32 = 724;
        const HEIGHT: u32 = 688;
        const SCALE: u32 = 2;
        ctx.set_pixels_per_point(SCALE as f32);
        let sheet = Rect::from_min_size(Pos2::ZERO, vec2(WIDTH as f32, HEIGHT as f32));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(sheet),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx
                    .layer_painter(egui::LayerId::background())
                    .with_clip_rect(sheet);
                let heading = |y, text| {
                    painter.text(
                        pos2(sheet.center().x, y),
                        Align2::CENTER_CENTER,
                        text,
                        crate::ui::fonts::font_display_round(ctx, 21.),
                        Color32::from_gray(239),
                    )
                };
                let card_rect = |i, cols, top: f32, size: Vec2| {
                    let row = i / cols;
                    let col = i % cols;
                    let gap = 14.;
                    let row_width = cols as f32 * (size.x + gap) - gap;
                    Rect::from_min_size(
                        pos2(
                            (sheet.width() - row_width) * 0.5 + col as f32 * (size.x + gap),
                            top + row as f32 * (size.y + gap),
                        ),
                        size,
                    )
                };
                heading(30., "Material 3 Expressive palettes");
                for (i, &preset) in PALETTE_PRESETS.iter().enumerate() {
                    let pal = palette_for_preset(
                        preset,
                        M3eColorScheme::Expressive,
                        M3eContrast::Standard,
                        true,
                    );
                    let tones = palette_swatch_tones(preset, &pal);
                    assert!(
                        contrast_ratio(Color32::WHITE, tones[0]) >= 4.5,
                        "{preset:?}"
                    );
                    let rect = if i < 8 {
                        card_rect(i, 4, 56., PALETTE_SIZE)
                    } else {
                        card_rect(i - 8, 3, 236., PALETTE_SIZE)
                    };
                    paint_preview_card(
                        &painter,
                        rect,
                        PALETTE_RADIUS,
                        tones[0],
                        palette_mesh(PALETTE_SIZE, i, tones),
                        m3e_color_preset_label(AppLanguage::En, preset),
                        true,
                    );
                }

                heading(355., "M3E color schemes · Ocean Blue");
                let scheme_size = vec2(148., 80.);
                for (i, &scheme) in M3eColorScheme::ALL.iter().enumerate() {
                    let pal = generate_palette(
                        M3eColorPreset::OceanBlue.seed_rgb(),
                        scheme,
                        M3eContrast::Standard,
                        true,
                    );
                    let tones = scheme_swatch_tones(scheme, &pal);
                    paint_preview_card(
                        &painter,
                        card_rect(i, 3, 381., scheme_size),
                        SCHEME_RADIUS,
                        tones[0],
                        scheme_mesh(scheme_size, i, tones),
                        m3e_scheme_label(AppLanguage::En, scheme),
                        false,
                    );
                }
            },
        );
        let atlas = &output
            .textures_delta
            .set
            .iter()
            .find(|(id, delta)| *id == egui::TextureId::default() && delta.pos.is_none())
            .expect("full atlas on the first frame")
            .1
            .image;
        let (atlas_size, atlas) = match atlas {
            egui::ImageData::Font(font) => (font.size, font.srgba_pixels(None).collect::<Vec<_>>()),
            egui::ImageData::Color(color) => (color.size, color.pixels.clone()),
        };
        let mut preview = RgbImage::from_pixel(WIDTH * SCALE, HEIGHT * SCALE, Rgb([19, 19, 23]));
        for primitive in ctx.tessellate(output.shapes, output.pixels_per_point) {
            if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                assert_eq!(mesh.texture_id, egui::TextureId::default());
                rasterize(
                    &mut preview,
                    &mesh,
                    primitive.clip_rect,
                    atlas_size,
                    &atlas,
                    SCALE as f32,
                );
            }
        }
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/swatches_preview.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        preview.save(&path).expect("save swatch contact sheet");
        println!("Exported {}", path.display());
    }

    #[test]
    fn rainbow_has_neutral_base_and_fruit_salad_has_exact_12_shape_collage() {
        let pal = generate_palette(
            M3eColorPreset::OceanBlue.seed_rgb(),
            M3eColorScheme::Rainbow,
            M3eContrast::Standard,
            true,
        );
        let rainbow_tones = scheme_swatch_tones(M3eColorScheme::Rainbow, &pal);
        let (_, chroma, _) = rgb_to_oklch(rainbow_tones[0].r(), rainbow_tones[0].g(), rainbow_tones[0].b());
        assert!(chroma < 0.01, "Rainbow base must be C=0 neutral, got chroma={chroma}");

        let shapes = fruit_salad_scheme();
        assert_eq!(shapes.len(), 16, "Fruit Salad exact 12-shape collage includes two 3-ring concentric sectors (16 polygons)");
        for (poly, tone) in &shapes {
            assert!(*tone <= 5);
            assert_triangulated(&poly.mesh(|p| p, &[], Color32::WHITE));
        }

        // Verify all 9 scheme cards strictly clear the lower-left label safe zone at SCHEME_SIZE (440×220).
        let label_right = (SCHEME_SIZE.x * SCHEME_LABEL_FRACTION) as i32;
        let label_top = (SCHEME_SIZE.y * 0.65) as i32;
        for (i, &scheme) in M3eColorScheme::ALL.iter().enumerate() {
            let p = generate_palette(
                M3eColorPreset::OceanBlue.seed_rgb(),
                scheme,
                M3eContrast::Standard,
                true,
            );
            let tones = scheme_swatch_tones(scheme, &p);
            let mesh = scheme_mesh(SCHEME_SIZE, i, tones);
            for y in (label_top..216).step_by(4) {
                for x in (8..label_right).step_by(4) {
                    assert_eq!(
                        solid_tone_at(&mesh, pos2(x as f32, y as f32)),
                        None,
                        "{scheme:?} intrudes into label safe zone at ({x}, {y})"
                    );
                }
            }
        }
    }
}
