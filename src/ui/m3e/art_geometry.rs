use std::collections::HashSet;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use egui::{pos2, vec2, Color32, Mesh, Pos2, Rect, Vec2};

use super::shapes::{ear_clip_triangulate, CubicBezier};

pub(super) const AA_FEATHER_PX: f32 = 0.85;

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
                for step in 1..=24 {
                    let [x, y] = curve.eval(step as f32 / 24.0);
                    points.push(pos2(x, y));
                }
                previous = p3;
            }
        }
    }
    points
}

pub(super) fn radial_wave(center: Pos2, base: f32, amp: f32, lobes: usize, deg: f32) -> Polygon {
    let steps = (lobes * 16).max(96);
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
    let mut points = Vec::with_capacity(n * 13);
    for i in 0..n {
        let vertex = vertices[i];
        let start = vertex.lerp(vertices[(i + n - 1) % n], fraction);
        let end = vertex.lerp(vertices[(i + 1) % n], fraction);
        for step in 0..=12 {
            let t = step as f32 / 12.0;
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
    let mut points = Vec::with_capacity(52);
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
            points.extend(arc(center, r, start, FRAC_PI_2, 12));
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

fn signed_area(points: &[Pos2]) -> f32 {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.x * b.y - a.y * b.x)
        .sum()
}

fn tri_area(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn clip_half_plane_tagged(
    points: &[(Pos2, bool)],
    a: Pos2,
    b: Pos2,
    output: &mut Vec<(Pos2, bool)>,
) {
    output.clear();
    let Some(&last) = points.last() else { return };
    let mut previous = last;
    let mut distance = cross(a, b, previous.0);
    for &point in points {
        let next = cross(a, b, point.0);
        if distance >= 0.0 && next >= 0.0 {
            output.push(point);
        } else if distance >= 0.0 && next < 0.0 {
            let hit = previous.0.lerp(point.0, distance / (distance - next));
            output.push((hit, true));
        } else if distance < 0.0 && next >= 0.0 {
            let hit = previous.0.lerp(point.0, distance / (distance - next));
            output.push((hit, previous.1));
            output.push(point);
        }
        previous = point;
        distance = next;
    }
}

/// Shorten an outward feather along its extrusion ray at the first clip edge it hits.
fn clip_feather_point(inner: Pos2, outer: Pos2, clip_edges: &[(Pos2, Pos2)]) -> Pos2 {
    let mut fraction = 1.0_f32;
    for &(a, b) in clip_edges {
        let end = cross(a, b, outer);
        if end < 0.0 {
            let start = cross(a, b, inner).max(0.0);
            fraction = fraction.min(start / (start - end));
        }
    }
    inner + (outer - inner) * fraction
}

fn emit_edge_skirt(
    mesh: &mut Mesh,
    a: Pos2,
    b: Pos2,
    fill: Color32,
    feather_width: f32,
    clip_edges: &[(Pos2, Pos2)],
) {
    let edge = b - a;
    let len = edge.length();
    if !len.is_finite() || len <= 1e-4 {
        return;
    }
    let dir = edge / len;
    let normal = vec2(dir.y, -dir.x) * feather_width;
    let transparent = Color32::from_rgba_premultiplied(0, 0, 0, 0);
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(a, fill);
    mesh.colored_vertex(clip_feather_point(a, a + normal, clip_edges), transparent);
    mesh.colored_vertex(clip_feather_point(b, b + normal, clip_edges), transparent);
    mesh.colored_vertex(b, fill);
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

/// Appends an outward miter-clamped anti-aliasing feathering skirt around a closed contour ring.
fn add_aa_fringe(
    mesh: &mut Mesh,
    contour: &[Pos2],
    fill: Color32,
    feather_width: f32,
    clip_edges: &[(Pos2, Pos2)],
) {
    if feather_width <= 0.0 || fill == Color32::TRANSPARENT || contour.len() < 3 {
        return;
    }
    let mut ring: Vec<Pos2> = Vec::with_capacity(contour.len());
    for &p in contour {
        if !p.is_finite() {
            return;
        }
        if ring.last().is_none_or(|&prev| (p - prev).length_sq() > 1e-6) {
            ring.push(p);
        }
    }
    while ring.len() >= 2 && (ring[ring.len() - 1] - ring[0]).length_sq() <= 1e-6 {
        ring.pop();
    }
    if ring.len() < 3 {
        return;
    }
    let area = signed_area(&ring);
    if !area.is_finite() || area.abs() < 1e-5 {
        return;
    }
    if area < 0.0 {
        ring.reverse();
    }

    let n = ring.len();
    let mut outer = Vec::with_capacity(n);
    for i in 0..n {
        let prev = ring[(i + n - 1) % n];
        let curr = ring[i];
        let next = ring[(i + 1) % n];
        let e_prev = (curr - prev).normalized();
        let e_next = (next - curr).normalized();
        let n_prev = vec2(e_prev.y, -e_prev.x);
        let n_next = vec2(e_next.y, -e_next.x);
        let bisector = n_prev + n_next;
        let offset = if bisector.length_sq() < 1e-6 {
            n_next * feather_width
        } else {
            let dir = bisector.normalized();
            // Clamping dot >= 0.5 bounds miter length to <= 2.0 * feather_width.
            let denom = dir.dot(n_next).max(0.5);
            dir * (feather_width / denom)
        };
        outer.push(clip_feather_point(curr, curr + offset, clip_edges));
    }

    let transparent = Color32::from_rgba_premultiplied(0, 0, 0, 0);
    let base = mesh.vertices.len() as u32;
    for i in 0..n {
        mesh.colored_vertex(ring[i], fill);
        mesh.colored_vertex(outer[i], transparent);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let a_in = ring[i];
        let b_in = ring[j];
        let a_out = outer[i];
        let b_out = outer[j];
        if tri_area(a_in, a_out, b_out) >= 0.0 && tri_area(a_in, b_out, b_in) >= 0.0 {
            let vi = base + (i as u32) * 2;
            let vj = base + (j as u32) * 2;
            mesh.add_triangle(vi, vi + 1, vj + 1);
            mesh.add_triangle(vi, vj + 1, vj);
        } else {
            emit_edge_skirt(mesh, a_in, b_in, fill, feather_width, clip_edges);
        }
    }
}

fn chain_boundary_segments(segments: &[(Pos2, Pos2)]) -> (Vec<Vec<Pos2>>, Vec<(Pos2, Pos2)>) {
    let mut used = vec![false; segments.len()];
    let mut rings = Vec::new();
    let mut open = Vec::new();
    let eps_sq = 1e-2_f32;

    for start_idx in 0..segments.len() {
        if used[start_idx] {
            continue;
        }
        used[start_idx] = true;
        let (first_a, mut cur_b) = segments[start_idx];
        let mut chain = vec![first_a, cur_b];
        let mut chain_indices = vec![start_idx];
        let mut closed = false;

        loop {
            if chain.len() >= 3 && (cur_b - first_a).length_sq() <= eps_sq {
                chain.pop();
                closed = true;
                break;
            }
            let mut best: Option<(usize, f32)> = None;
            for (k, &(sa, _)) in segments.iter().enumerate() {
                if used[k] {
                    continue;
                }
                let d2 = (sa - cur_b).length_sq();
                if d2 <= eps_sq && best.is_none_or(|(_, bd)| d2 < bd) {
                    best = Some((k, d2));
                }
            }
            if let Some((next_idx, _)) = best {
                used[next_idx] = true;
                chain_indices.push(next_idx);
                cur_b = segments[next_idx].1;
                chain.push(cur_b);
            } else {
                break;
            }
        }

        if closed && chain.len() >= 3 {
            rings.push(chain);
        } else {
            for idx in chain_indices {
                open.push(segments[idx]);
            }
        }
    }

    (rings, open)
}

fn compute_tri_boundary(triangles: &[[u32; 3]]) -> Vec<[bool; 3]> {
    let directed: HashSet<(u32, u32)> = triangles
        .iter()
        .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
        .collect();
    triangles
        .iter()
        .map(|&[a, b, c]| [
            !directed.contains(&(b, a)),
            !directed.contains(&(c, b)),
            !directed.contains(&(a, c)),
        ])
        .collect()
}

pub(super) struct Polygon {
    points: Vec<Pos2>,
    triangles: Vec<[u32; 3]>,
    contour: Vec<u32>,
    tri_boundary: Vec<[bool; 3]>,
}

impl Polygon {
    pub(super) fn new(mut points: Vec<Pos2>) -> Self {
        if points.first() == points.last() {
            points.pop();
        }
        if signed_area(&points) < 0.0 {
            points.reverse();
        }
        let triangles = ear_clip_triangulate(&points);
        let contour = (0..points.len() as u32).collect();
        let tri_boundary = compute_tri_boundary(&triangles);
        Self {
            points,
            triangles,
            contour,
            tri_boundary,
        }
    }

    pub(super) fn fan(mut boundary: Vec<Pos2>, center: Pos2) -> Self {
        if boundary.first() == boundary.last() {
            boundary.pop();
        }
        if signed_area(&boundary) < 0.0 {
            boundary.reverse();
        }
        let n = boundary.len() as u32;
        let triangles: Vec<[u32; 3]> = (0..n).map(|i| [n, i, (i + 1) % n]).collect();
        let contour = (0..n).collect();
        let tri_boundary = compute_tri_boundary(&triangles);
        boundary.push(center);
        Self {
            points: boundary,
            triangles,
            contour,
            tri_boundary,
        }
    }

    pub(super) fn sector(mut boundary: Vec<Pos2>, center: Pos2) -> Self {
        let mut check = boundary.clone();
        check.push(center);
        if signed_area(&check) < 0.0 {
            boundary.reverse();
        }
        let n = boundary.len() as u32;
        let triangles: Vec<[u32; 3]> = (1..n).map(|i| [n, i - 1, i]).collect();
        let contour = (0..=n).collect();
        let tri_boundary = compute_tri_boundary(&triangles);
        boundary.push(center);
        Self {
            points: boundary,
            triangles,
            contour,
            tri_boundary,
        }
    }

    pub(super) fn mesh(&self, map: impl Fn(Pos2) -> Pos2, clip: &[Pos2], fill: Color32) -> Mesh {
        let points: Vec<_> = self.points.iter().copied().map(map).collect();
        let mut mesh = Mesh::default();
        if clip.is_empty() {
            for &point in &points {
                mesh.colored_vertex(point, fill);
            }
            mesh.indices
                .extend(self.triangles.iter().flatten().copied());
            let contour: Vec<Pos2> = self.contour.iter().map(|&i| points[i as usize]).collect();
            add_aa_fringe(&mut mesh, &contour, fill, AA_FEATHER_PX, &[]);
            return mesh;
        }

        let edges: Vec<_> = clip
            .iter()
            .copied()
            .zip(clip.iter().copied().cycle().skip(1))
            .collect();
        let mut visible: Vec<(Pos2, bool)> = Vec::with_capacity(12);
        let mut buffer: Vec<(Pos2, bool)> = Vec::with_capacity(12);
        let mut boundary_segments: Vec<(Pos2, Pos2)> = Vec::new();
        // Intersect individual triangles. A clipped concave boundary can have disjoint pieces.
        for (triangle, &bflags) in self.triangles.iter().zip(&self.tri_boundary) {
            visible.clear();
            for k in 0..3 {
                visible.push((points[triangle[k] as usize], bflags[k]));
            }
            for &(a, b) in &edges {
                if visible.iter().any(|&(p, _)| cross(a, b, p) < 0.0) {
                    clip_half_plane_tagged(&visible, a, b, &mut buffer);
                    std::mem::swap(&mut visible, &mut buffer);
                    if visible.len() < 3 {
                        break;
                    }
                }
            }
            if visible.len() >= 3 {
                let first = mesh.vertices.len() as u32;
                for &(point, _) in &visible {
                    mesh.colored_vertex(point, fill);
                }
                for i in 1..visible.len() as u32 - 1 {
                    mesh.add_triangle(first, first + i, first + i + 1);
                }
                for i in 0..visible.len() {
                    if visible[i].1 {
                        let a = visible[i].0;
                        let b = visible[(i + 1) % visible.len()].0;
                        if (b - a).length_sq() > 1e-6 {
                            boundary_segments.push((a, b));
                        }
                    }
                }
            }
        }
        let (rings, open) = chain_boundary_segments(&boundary_segments);
        for ring in rings {
            add_aa_fringe(&mut mesh, &ring, fill, AA_FEATHER_PX, &edges);
        }
        for (a, b) in open {
            emit_edge_skirt(&mut mesh, a, b, fill, AA_FEATHER_PX, &edges);
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aa_fringe_emits_finite_cw_triangles_and_transparent_skirt_for_curves_and_polygons() {
        let wave = radial_wave(pos2(80.0, 80.0), 40.0, 8.0, 8, 12.0);
        let clip = rounded_rect(Rect::from_min_size(Pos2::ZERO, vec2(120.0, 100.0)), [20.0; 4]);
        for mesh in [
            wave.mesh(|p| p, &[], Color32::WHITE),
            wave.mesh(|p| p, &clip, Color32::from_rgb(120, 180, 255)),
        ] {
            assert!(mesh.is_valid() && !mesh.indices.is_empty());
            assert!(mesh.vertices.iter().all(|v| v.pos.is_finite()));
            let opaque_count = mesh
                .vertices
                .iter()
                .filter(|v| v.color != Color32::TRANSPARENT)
                .count();
            let skirt_count = mesh
                .vertices
                .iter()
                .filter(|v| v.color == Color32::TRANSPARENT)
                .count();
            assert!(opaque_count > 0 && skirt_count > 0);
            assert!(mesh.triangles().all(|[a, b, c]| {
                tri_area(
                    mesh.vertices[a as usize].pos,
                    mesh.vertices[b as usize].pos,
                    mesh.vertices[c as usize].pos,
                ) >= -0.01
            }));
        }
    }
}
