use std::f32::consts::{FRAC_PI_2, PI, TAU};

use egui::{pos2, vec2, Color32, Mesh, Pos2, Rect, Vec2};

use super::shapes::{ear_clip_triangulate, CubicBezier};

pub(super) enum PathSegment {
    Line([f32; 2]),
    Cubic([f32; 2], [f32; 2], [f32; 2]),
}

pub(super) fn sample_path(start: [f32; 2], segments: &[PathSegment]) -> Vec<Pos2> {
    let mut previous = start;
    let mut points = vec![pos2(start[0], start[1])];
    for segment in segments {
        match *segment {
            PathSegment::Line(end) => {
                points.push(pos2(end[0], end[1]));
                previous = end;
            }
            PathSegment::Cubic(p1, p2, p3) => {
                let curve = CubicBezier {
                    p0: previous,
                    p1,
                    p2,
                    p3,
                };
                for step in 1..=20 {
                    let [x, y] = curve.eval(step as f32 / 20.0);
                    points.push(pos2(x, y));
                }
                previous = p3;
            }
        }
    }
    points
}

pub(super) fn radial_wave(center: Pos2, base: f32, amp: f32, lobes: usize, deg: f32) -> Polygon {
    let steps = (lobes * 12).max(48);
    let points = (0..steps)
        .map(|i| {
            let t = TAU * i as f32 / steps as f32;
            center + Vec2::angled(t + deg.to_radians()) * (base + amp * (lobes as f32 * t).cos())
        })
        .collect();
    Polygon::fan(points, center)
}

pub(super) fn rounded_vertices(vertices: &[Pos2], fraction: f32) -> Vec<Pos2> {
    let n = vertices.len();
    let mut points = Vec::with_capacity(n * 9);
    for i in 0..n {
        let vertex = vertices[i];
        let start = vertex.lerp(vertices[(i + n - 1) % n], fraction);
        let end = vertex.lerp(vertices[(i + 1) % n], fraction);
        for step in 0..=8 {
            let t = step as f32 / 8.0;
            points.push(start.lerp(vertex, t).lerp(vertex.lerp(end, t), t));
        }
    }
    points
}

pub(super) fn arc(
    center: Pos2,
    radius: f32,
    start: f32,
    sweep: f32,
    steps: usize,
) -> impl Iterator<Item = Pos2> {
    (0..=steps)
        .map(move |i| center + Vec2::angled(start + sweep * i as f32 / steps as f32) * radius)
}

/// Clockwise convex clip boundary. Radius order is top-left, top-right, bottom-right, bottom-left.
pub(super) fn rounded_rect(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let mut points = Vec::with_capacity(36);
    let corners = [
        (rect.left_top(), vec2(1.0, 1.0)),
        (rect.right_top(), vec2(-1.0, 1.0)),
        (rect.right_bottom(), vec2(-1.0, -1.0)),
        (rect.left_bottom(), vec2(1.0, -1.0)),
    ];
    for (i, ((corner, inward), radius)) in corners.into_iter().zip(radii).enumerate() {
        let r = radius.min(rect.width().min(rect.height()) * 0.5);
        if r <= 0.0 {
            points.push(corner);
        } else {
            let center = corner + inward * r;
            let start = PI + i as f32 * FRAC_PI_2;
            points.extend(arc(center, r, start, FRAC_PI_2, 8));
        }
    }
    points
}

pub(super) fn rotate(point: Pos2, center: Pos2, deg: f32) -> Pos2 {
    center + egui::emath::Rot2::from_angle(deg.to_radians()) * (point - center)
}

fn cross(a: Pos2, b: Pos2, point: Pos2) -> f32 {
    let edge = b - a;
    let delta = point - a;
    edge.x * delta.y - edge.y * delta.x
}

pub(super) fn clip_half_plane(points: &[Pos2], a: Pos2, b: Pos2, output: &mut Vec<Pos2>) {
    output.clear();
    let Some(&last) = points.last() else { return };
    let mut previous = last;
    let mut distance = cross(a, b, previous);
    for &point in points {
        let next = cross(a, b, point);
        if (distance < 0.0) != (next < 0.0) {
            output.push(previous.lerp(point, distance / (distance - next)));
        }
        if next >= 0.0 {
            output.push(point);
        }
        previous = point;
        distance = next;
    }
}

pub(super) struct Polygon {
    points: Vec<Pos2>,
    triangles: Vec<[u32; 3]>,
}

impl Polygon {
    pub(super) fn new(mut points: Vec<Pos2>) -> Self {
        if points.first() == points.last() {
            points.pop();
        }
        let area: f32 = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| a.x * b.y - a.y * b.x)
            .sum();
        if area < 0.0 {
            points.reverse();
        }
        let triangles = ear_clip_triangulate(&points);
        Self { points, triangles }
    }

    pub(super) fn fan(mut boundary: Vec<Pos2>, center: Pos2) -> Self {
        let n = boundary.len() as u32;
        let triangles = (0..n).map(|i| [n, i, (i + 1) % n]).collect();
        boundary.push(center);
        Self {
            points: boundary,
            triangles,
        }
    }

    pub(super) fn sector(mut boundary: Vec<Pos2>, center: Pos2) -> Self {
        let n = boundary.len() as u32;
        let triangles = (1..n).map(|i| [n, i - 1, i]).collect();
        boundary.push(center);
        Self {
            points: boundary,
            triangles,
        }
    }

    pub(super) fn mesh(&self, map: impl Fn(Pos2) -> Pos2, clip: &[Pos2], fill: Color32) -> Mesh {
        let points: Vec<_> = self.points.iter().copied().map(map).collect();
        let mut mesh = Mesh::default();
        if clip.is_empty() {
            for point in points {
                mesh.colored_vertex(point, fill);
            }
            mesh.indices
                .extend(self.triangles.iter().flatten().copied());
            return mesh;
        }

        let edges: Vec<_> = clip
            .iter()
            .copied()
            .zip(clip.iter().copied().cycle().skip(1))
            .collect();
        let mut visible = Vec::with_capacity(12);
        let mut buffer = Vec::with_capacity(12);
        // Intersect individual triangles. A clipped concave boundary can have disjoint pieces.
        for triangle in &self.triangles {
            visible.clear();
            visible.extend(triangle.map(|i| points[i as usize]));
            for &(a, b) in &edges {
                if visible.iter().any(|&p| cross(a, b, p) < 0.0) {
                    clip_half_plane(&visible, a, b, &mut buffer);
                    std::mem::swap(&mut visible, &mut buffer);
                    if visible.len() < 3 {
                        break;
                    }
                }
            }
            if visible.len() >= 3 {
                let first = mesh.vertices.len() as u32;
                for &point in &visible {
                    mesh.colored_vertex(point, fill);
                }
                for i in 1..visible.len() as u32 - 1 {
                    mesh.add_triangle(first, first + i, first + i + 1);
                }
            }
        }
        mesh
    }
}
