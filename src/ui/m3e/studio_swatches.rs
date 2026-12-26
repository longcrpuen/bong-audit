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
const SCHEME_SIZE: Vec2 = vec2(260., 88.);
const PALETTE_RADIUS: f32 = 20.;
const SCHEME_RADIUS: f32 = 22.;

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

fn collage_field(top: f32, shoulder: f32, hip: f32, foot: f32) -> Polygon {
    Polygon::new(sample_path(
        [top, -12.],
        &[
            L([281., -12.]),
            L([281., 200.]),
            L([foot, 200.]),
            L([foot, 97.]),
            C([foot, 73.], [hip + 18., 60.], [hip, 55.]),
            C([hip - 22., 50.], [shoulder + 20., 43.], [shoulder, 29.]),
            C([top + 6., 14.], [top, 3.], [top, -12.]),
        ],
    ))
}

// Slot zero is the card surface. The continuous field and overlapping pieces
// expose all five accent roles without punching gaps through to that surface.
fn collages() -> &'static [Vec<(Polygon, usize)>; 9] {
    static COLLAGES: OnceLock<[Vec<(Polygon, usize)>; 9]> = OnceLock::new();
    COLLAGES.get_or_init(|| {
        let flower = |x, y, radius, amplitude, lobes, degrees| {
            radial_wave(pos2(x, y), radius, amplitude, lobes, degrees)
        };
        let burst = |x, y, outer, inner, tips, deg| soft_burst(pos2(x, y), outer, inner, tips, deg);
        let poly = |x, y, r, sides, deg| rounded_poly(pos2(x, y), r, sides, deg);
        let capsule = |x, y, w, h, deg| pill(pos2(x, y), vec2(w, h), h * 0.5, deg);
        let circle = |x, y, r| flower(x, y, r, 0., 1, 0.);
        [
            // Expressive: rippled canopies thread into a soft diagonal beam.
            vec![
                (collage_field(73., 110., 151., 207.), 1),
                (flower(231., 31., 57., 7., 6, 8.), 2),
                (flower(126., 17., 38., 5., 6, 12.), 3),
                (capsule(185., 48., 84., 32., 32.), 5),
                (flower(164., 22., 29., 4., 5, 20.), 2),
                (circle(148., 11., 14.), 4),
                (arch(pos2(250., 117.), vec2(67., 112.), -16.), 3),
            ],
            // Vibrant: kite facets, a burst, and a pair of punched-up corners.
            vec![
                (collage_field(70., 111., 158., 210.), 2),
                (poly(227., 29., 62., 5, -22.), 1),
                (poly(127., 13., 38., 6, 12.), 3),
                (burst(164., 23., 39., 26., 6, 8.), 5),
                (poly(209., 61., 39., 4, 0.), 3),
                (poly(189., 43., 18., 4, 0.), 4),
                (capsule(258., 137., 178., 40., 77.), 1),
            ],
            // Tonal Spot: broad overlapping disks and a rising half-circle.
            vec![
                (collage_field(75., 114., 161., 206.), 1),
                (circle(232., 13., 60.), 3),
                (circle(153., 20., 43.), 2),
                (circle(115., 6., 30.), 3),
                (circle(205., 50., 34.), 5),
                (circle(172., 28., 18.), 4),
                (semi(pos2(252., 113.), 49., 0.), 2),
            ],
            // Fidelity: rounded diamonds linked by an oblique capsule.
            vec![
                (collage_field(79., 111., 151., 197.), 3),
                (capsule(235., 19., 107., 67., 33.), 2),
                (poly(123., 10., 35., 4, 0.), 1),
                (capsule(159., 30., 88., 26., 30.), 5),
                (poly(192., 48., 34., 4, 0.), 1),
                (poly(188., 40., 18., 4, 0.), 4),
                (arch(pos2(244., 138.), vec2(71., 164.), -13.), 2),
            ],
            // Content: opposing leaves and a folded terminal arch.
            vec![
                (collage_field(77., 119., 152., 205.), 2),
                (
                    leaf(pos2(193., -12.), pos2(272., 64.), [0., 32., 32., 34.]),
                    1,
                ),
                (
                    leaf(pos2(91., -10.), pos2(183., 42.), [28., 2., 28., 25.]),
                    3,
                ),
                (
                    leaf(pos2(145., 12.), pos2(215., 57.), [24., 26., 2., 26.]),
                    5,
                ),
                (circle(186., 31., 14.), 4),
                (arch(pos2(227., 87.), vec2(52., 65.), -28.), 3),
                (
                    leaf(pos2(238., 49.), pos2(282., 200.), [22., 0., 0., 18.]),
                    1,
                ),
            ],
            // Rainbow: offset arcs cascade diagonally into a scalloped crest.
            vec![
                (collage_field(78., 110., 151., 201.), 1),
                (semi(pos2(229., 87.), 86., -12.), 2),
                (semi(pos2(219., 83.), 60., -16.), 3),
                (semi(pos2(209., 77.), 37., -16.), 4),
                (flower(118., 4., 32., 4., 7, 0.), 5),
                (flower(157., 21., 22., 3., 6, 12.), 3),
                (
                    leaf(pos2(229., 62.), pos2(279., 200.), [25., 22., 0., 18.]),
                    5,
                ),
            ],
            // Fruit Salad: overlapping lobes with a bright split segment.
            vec![
                (collage_field(75., 114., 154., 206.), 1),
                (flower(229., 34., 59., 5., 7, 6.), 2),
                (semi(pos2(120., 2.), 34., 180.), 3),
                (flower(155., 24., 28., 5., 4, 22.), 5),
                (semi(pos2(190., 39.), 35., 32.), 4),
                (flower(210., 58., 30., 4., 5, 12.), 3),
                (arch(pos2(256., 127.), vec2(69., 128.), -13.), 5),
            ],
            // Neutral: flattened ovals and a rosette, grounded by an upright arch.
            vec![
                (collage_field(77., 116., 155., 198.), 1),
                (arch(pos2(252., 93.), vec2(81., 161.), -9.), 2),
                (capsule(126., 9., 82., 34., 14.), 3),
                (flower(180., 28., 33., 2.8, 10, 0.), 3),
                (circle(177., 25., 17.), 4),
                (capsule(217., 65., 59., 29., 41.), 5),
                (capsule(250., 13., 70., 36., 8.), 3),
            ],
            // Monochrome: grayscale quarter sectors, stairs and rounded blocks.
            vec![
                (collage_field(74., 110., 147., 206.), 1),
                (panel(192., -10., 275., 68.), 2),
                (quarter(99., -3., 45., 0.), 3),
                (
                    outline(&[
                        [127., -4.],
                        [150., -4.],
                        [150., 16.],
                        [174., 16.],
                        [174., 37.],
                        [156., 37.],
                        [156., 24.],
                        [127., 24.],
                    ]),
                    5,
                ),
                (poly(191., 39., 30., 4, 8.), 3),
                (circle(184., 34., 14.), 4),
                (arch(pos2(247., 128.), vec2(66., 151.), -9.), 3),
            ],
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

pub(super) fn scheme_mesh(size: Vec2, index: usize, tones: [Color32; 6]) -> Mesh {
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    let clip = rounded_rect(rect, [SCHEME_RADIUS; 4]);
    let map = swatch_transform(size, SCHEME_SIZE);
    let mut mesh = Mesh::default();
    for (shape, tone) in &collages()[index % M3eColorScheme::ALL.len()] {
        mesh.append(shape.mesh(&map, &clip, tones[*tone]));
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
    fn scheme_collages_link_ceiling_to_floor_with_a_solid_tonal_field() {
        for size in [
            vec2(112., 76.),
            vec2(140., 80.),
            vec2(156., 80.),
            SCHEME_SIZE,
        ] {
            for (i, &scheme) in M3eColorScheme::ALL.iter().enumerate() {
                assert!((6..=8).contains(&collages()[i].len()));
                let pal = generate_palette(DEFAULT_M3E_SEED, scheme, M3eContrast::Standard, true);
                let tones = scheme_swatch_tones(scheme, &pal);
                let unique: std::collections::HashSet<_> = tones.into_iter().collect();
                assert_eq!(unique.len(), 6, "{scheme:?}: {tones:?}");
                let mesh = scheme_mesh(size, i, tones);
                assert_clipped(&mesh, size, SCHEME_RADIUS);
                assert!(
                    tones[1..]
                        .iter()
                        .all(|tone| mesh.vertices.iter().any(|v| v.color == *tone))
                );
                assert!(
                    (25..43).any(
                        |x| solid_tone_at(&mesh, pos2(size.x * x as f32 / 100., 0.1)).is_some()
                    ),
                    "{scheme:?} misses the start of its ceiling at {size:?}"
                );
                assert!(
                    solid_tone_at(&mesh, pos2(size.x * 0.81, size.y - 0.7)).is_some(),
                    "{scheme:?} misses the floor at {size:?}"
                );
                for y in [0.65, 0.78, 0.89] {
                    for x in [0.14, 0.27, 0.40, 0.47] {
                        let p = pos2(size.x * x, size.y * y);
                        assert_eq!(
                            solid_tone_at(&mesh, p),
                            None,
                            "{scheme:?} covers label at {p:?}"
                        );
                    }
                }
                for y in (5..size.y as i32 - 3).step_by(5) {
                    for x in [0.82, 0.87, 0.92] {
                        let p = pos2(size.x * x, y as f32);
                        if card_sdf(size, SCHEME_RADIUS, p) < -1.0 {
                            assert!(
                                solid_tone_at(&mesh, p).is_some(),
                                "{scheme:?} leaves a gap at {p:?} in {size:?}"
                            );
                        }
                    }
                }
            }
        }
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

        painter.rect_stroke(
            guide,
            2,
            Stroke::new(0.5_f32, unorm_tint(Color32::WHITE, 0.16)),
            StrokeKind::Inside,
        );
        painter.galley(label, galley, Color32::WHITE);
    }

    #[test]
    #[ignore = "exports target/swatches_preview.png for visual inspection"]
    fn export_swatches_preview_png() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::default());
        const WIDTH: u32 = 724;
        const HEIGHT: u32 = 666;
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

                heading(355., "M3E color schemes");
                let scheme_size = vec2(156., 80.);
                for (i, &scheme) in M3eColorScheme::ALL.iter().enumerate() {
                    let pal = generate_palette(
                        M3eColorPreset::Indigo.seed_rgb(),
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
}
