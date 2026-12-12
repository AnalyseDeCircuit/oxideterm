use super::*;

fn cross(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

// A union shader cannot reproduce repeated alpha blending in overlapping interiors.
fn shared_edge_mask(vertices: &[[f32; 2]; 6]) -> Option<u32> {
    for a in 0..3 {
        let (p, q) = (vertices[a], vertices[(a + 1) % 3]);
        for b in 0..3 {
            let (r, s) = (vertices[3 + b], vertices[3 + (b + 1) % 3]);
            if (p == r && q == s) || (p == s && q == r) {
                let left = cross(p, q, vertices[(a + 2) % 3]);
                let right = cross(p, q, vertices[3 + (b + 2) % 3]);
                return (left.is_finite()
                    && right.is_finite()
                    && ((left > 0.0 && right < 0.0) || (left < 0.0 && right > 0.0)))
                    .then_some((1 << a) | (1 << (3 + b)));
            }
        }
    }
    None
}

fn coverage_vertices(
    path: &Path<ScaledPixels>,
    vertices: &[[f32; 2]; 6],
    boundary_edges: u32,
) -> [[f32; 2]; 6] {
    let bounds = path.bounds;
    let (left, top) = (bounds.origin.x.0 - 1.0, bounds.origin.y.0 - 1.0);
    let (right, bottom) = (bounds.right().0 + 1.0, bounds.bottom().0 + 1.0);
    let coverage_quad = [
        [left, top],
        [right, top],
        [left, bottom],
        [left, bottom],
        [right, top],
        [right, bottom],
    ];
    let count = path.vertices.len();
    // Convex meshes can cover their AA fringe without shading the empty bounding rectangle.
    for edge_index in 0..count {
        if boundary_edges & (1 << edge_index) == 0 {
            continue;
        }
        let base = edge_index / 3 * 3;
        let (a, b) = (vertices[edge_index], vertices[base + (edge_index + 1) % 3]);
        let orientation = cross(vertices[base], vertices[base + 1], vertices[base + 2]).signum();
        if vertices[..count]
            .iter()
            .any(|point| cross(a, b, *point) * orientation < 0.0)
        {
            return coverage_quad;
        }
    }
    let mut expanded = [[0.0; 2]; 6];
    let limit = path
        .content_mask
        .bounds
        .size
        .width
        .0
        .max(path.content_mask.bounds.size.height.0)
        .max(1.0)
        * 2.0;
    for index in 0..count {
        let point = vertices[index];
        let mut normals = [[0.0; 2]; 2];
        let mut incident = 0;
        for edge_index in 0..count {
            if boundary_edges & (1 << edge_index) == 0 {
                continue;
            }
            let base = edge_index / 3 * 3;
            let (a, b) = (vertices[edge_index], vertices[base + (edge_index + 1) % 3]);
            if point != a && point != b {
                continue;
            }
            if incident == normals.len() {
                return coverage_quad;
            }
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let orientation =
                cross(vertices[base], vertices[base + 1], vertices[base + 2]).signum();
            let length = dx.hypot(dy);
            normals[incident] = [orientation * dy / length, -orientation * dx / length];
            incident += 1;
        }
        if incident != normals.len() {
            return coverage_quad;
        }
        let sum = [normals[0][0] + normals[1][0], normals[0][1] + normals[1][1]];
        let denominator = sum[0] * normals[0][0] + sum[1] * normals[0][1];
        if denominator <= f32::EPSILON {
            return coverage_quad;
        }
        let offset = [sum[0] / denominator, sum[1] / denominator];
        // Extreme miters retain bounded coverage instead of unstable clip-space coordinates.
        if !offset.iter().all(|value| value.is_finite())
            || offset[0] * offset[0] + offset[1] * offset[1] > limit * limit
        {
            return coverage_quad;
        }
        expanded[index] = [point[0] + offset[0], point[1] + offset[1]];
    }
    let first = expanded[0];
    expanded[count..].fill(first);
    expanded
}

pub(in crate::wgpu_renderer) fn simple_path(path: &Path<ScaledPixels>) -> Option<GpuSimplePath> {
    let gpui::BackgroundKind::Solid(color) = path.color.kind() else {
        return None;
    };
    if !matches!(path.vertices.len(), 3 | 6)
        || path.vertices.iter().any(|vertex| {
            vertex.st_position != gpui::point(0.0, 1.0)
                || !vertex.xy_position.x.0.is_finite()
                || !vertex.xy_position.y.0.is_finite()
        })
    {
        return None;
    }
    let mut vertices = [[0.0; 2]; 6];
    for (out, vertex) in vertices.iter_mut().zip(&path.vertices) {
        *out = [vertex.xy_position.x.0, vertex.xy_position.y.0];
    }
    for triangle in vertices[..path.vertices.len()].chunks_exact(3) {
        let area = cross(triangle[0], triangle[1], triangle[2]);
        if !area.is_finite() || area == 0.0 {
            return None;
        }
    }
    let boundary_edges = if path.vertices.len() == 3 {
        0b111
    } else {
        0b111111 & !shared_edge_mask(&vertices)?
    };
    Some(GpuSimplePath {
        content_mask: path.content_mask.bounds.into(),
        color: GpuHsla::from(SceneHsla::from(color)),
        expanded_vertices: coverage_vertices(path, &vertices, boundary_edges),
        vertices,
        boundary_edges,
        pad: [0; 3],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    #[test]
    fn analytic_fill_requires_one_triangle_or_a_full_shared_edge_with_opposite_interiors() {
        let mesh = |triangles: &[[[f32; 2]; 3]]| {
            let mut path = Path::new(point(px(0.), px(0.)));
            path.color = gpui::red().into();
            let st = point(0., 1.);
            for triangle in triangles {
                let [a, b, c] = triangle.map(|[x, y]| point(px(x), px(y)));
                path.push_triangle((a, b, c), (st, st, st));
            }
            path.scale(1.)
        };
        let a = [[0., 0.], [10., 0.], [0., 10.]];
        let quad = [[0., 10.], [10., 0.], [10., 10.]];
        assert_eq!(simple_path(&mesh(&[a])).unwrap().boundary_edges, 0b111);
        assert_eq!(
            simple_path(&mesh(&[a, quad])).unwrap().boundary_edges,
            0b110101
        );
        for b in [
            [[8., 0.], [14., 0.], [8., 2.]],
            [a[0], a[1], [4., 1.]],
            [a[0], a[1], [4., 0.]],
            [[20., 0.], [30., 0.], [20., 10.]],
        ] {
            assert!(simple_path(&mesh(&[a, b])).is_none(), "{b:?}");
        }
        let mut invalid = mesh(&[a]);
        invalid.vertices[0].xy_position.x = ScaledPixels(f32::NAN);
        assert!(simple_path(&invalid).is_none());
    }
}
