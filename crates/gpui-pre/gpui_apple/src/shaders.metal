#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

constant uint SIMPLE_PRIMITIVE_FLAG = 1u << 31;

float4 hsla_to_rgba(Hsla hsla);
float3 srgb_to_linear(float3 color);
float3 linear_to_srgb(float3 color);
float4 srgb_to_oklab(float4 color);
float4 oklab_to_srgb(float4 color);
float4 to_device_position_impl(float2 position,
                               constant Size_DevicePixels *viewport_size);
float4 to_device_position(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          constant Size_DevicePixels *viewport_size);
float4 to_device_position_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          TransformationMatrix transformation,
                          constant Size_DevicePixels *input_viewport_size);

float2 to_tile_position(float2 unit_vertex, AtlasTile tile,
                        constant Size_DevicePixels *atlas_size);
float4 distance_from_clip_rect_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                               Bounds_ScaledPixels clip_bounds, TransformationMatrix transformation);

struct ClippedVertex {
  float2 position;
  // The corner as a fraction of the original bounds.
  float2 unit_vertex;
};

ClippedVertex clip_to_mask(float2 unit_vertex, Bounds_ScaledPixels bounds,
                           Bounds_ScaledPixels mask);
float corner_dash_velocity(float dv1, float dv2);
float dash_alpha(float t, float period, float length, float dash_velocity,
                 float antialias_threshold);
float quarter_ellipse_sdf(float2 point, float2 radii);
float pick_corner_radius(float2 center_to_point, Corners_ScaledPixels corner_radii);
float quad_sdf(float2 point, Bounds_ScaledPixels bounds,
               Corners_ScaledPixels corner_radii, uint corner_shape);
float2 continuous_corner_spec(float corner_radius, float2 half_size, uint corner_shape);
float quad_sdf_impl(float2 center_to_point, float corner_radius, uint corner_shape,
                    float exponent);
float superellipse_corner_sdf(float2 point, float2 radii, float exponent);
float gaussian(float x, float sigma);
float4 over(float4 below, float4 above);
float radians(float degrees);

struct PreparedBackground {
  float4 color0 [[flat]];
  float4 color1 [[flat]];
  uint tag [[flat]];
};

PreparedBackground prepare_background(Background background);
float dither_offset(float2 position);
float4 background_color(PreparedBackground prepared, Background background,
                        Bounds_ScaledPixels bounds, float2 position);
bool has_rounded_corners(Corners_ScaledPixels corner_radii);
bool has_border(Edges_ScaledPixels border_widths);
bool is_shaped(Quad quad);

struct QuadFragmentInput {
  uint quad_id [[flat]];
  float4 position [[position]];
  float4 border_color [[flat]];
  PreparedBackground background;
};

constant float4 CULLED_POSITION = float4(0., 0., 0., 1.);

float quad_depth(uint quad_id, float depth_scale) {
  return saturate(float(quad_id + 1u) * depth_scale);
}

// Opaque rectangles are drawn by the opaque pass instead of the quad pass.
bool is_opaque_rectangle(Quad quad) {
  return quad.pad[2] == 0u && quad.background.tag == 0u && quad.background.solid.a >= 1.0 &&
         !has_rounded_corners(quad.corner_radii) &&
         !has_border(quad.border_widths);
}

vertex QuadFragmentInput quad_vertex(
    uint vertex_id [[vertex_id]], uint quad_id [[instance_id]],
    constant Quad *quads [[buffer(QuadInputIndex_Quads)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float *depth_scale [[buffer(GlobalInputIndex_DepthScale)]]) {
  Quad quad = quads[quad_id];
  if (*depth_scale > 0.0 && is_opaque_rectangle(quad)) {
    QuadFragmentInput culled = {};
    culled.position = CULLED_POSITION;
    return culled;
  }

  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  ClippedVertex clipped =
      clip_to_mask(unit_vertex, quad.bounds, quad.content_mask.bounds);
  float4 device_position =
      to_device_position_impl(clipped.position, viewport_size);
  device_position.z = quad_depth(quad_id, *depth_scale);
  float4 border_color = hsla_to_rgba(quad.border_color);
  bool simple = quad.pad[2] == 0u && !is_shaped(quad) && quad.background.tag == 0u;
  PreparedBackground background = prepare_background(quad.background);

  return QuadFragmentInput{
      quad_id | (simple ? SIMPLE_PRIMITIVE_FLAG : 0u),
      device_position,
      border_color,
      background};
}

// OxideTerm modification: eight 2x4 masks share a quad. Prefix popcounts
// recover the exact snapped edges, including alternating fractional widths.
uint braille_edge(uint lane, uint base, uint wide) {
    return lane * base + popcount(wide & ((1u << lane) - 1u));
}

float braille_coverage(Quad quad, float2 position) {
    uint metrics = quad.pad[2];
    uint base = metrics & 255u;
    uint wide = (metrics >> 8u) & 255u;
    uint height = (metrics >> 16u) & 255u;
    uint side = metrics >> 24u;
    float2 local = position - float2(quad.bounds.origin.x, quad.bounds.origin.y);
    uint2 p = uint2(local * (float(height) / quad.bounds.size.height));
    uint lane = p.x >= braille_edge(4u, base, wide) ? 4u : 0u;
    lane += p.x >= braille_edge(lane + 2u, base, wide) ? 2u : 0u;
    lane += p.x >= braille_edge(lane + 1u, base, wide) ? 1u : 0u;
    uint x = p.x - braille_edge(lane, base, wide);
    uint width = base + ((wide >> lane) & 1u);
    uint col = 2u * x + 1u >= width ? 1u : 0u;
    uint row = (4u * p.y + 2u) / height;
    uint bit = row == 3u ? 6u + col : row + 3u * col;
    uint word = lane >= 4u ? quad.pad[1] : quad.pad[0];
    uint ink = (word >> (8u * (lane & 3u) + bit)) & 1u;
    uint left = ((2u * col + 1u) * width + 2u - 2u * side) / 4u;
    uint top = ((2u * row + 1u) * height + 4u - 4u * side) / 8u;
    return x - left < side && p.y - top < side ? float(ink) : 0.0;
}

fragment float4 quad_fragment(QuadFragmentInput input [[stage_in]],
                              constant Quad *quads
                              [[buffer(QuadInputIndex_Quads)]]) {
  if ((input.quad_id & SIMPLE_PRIMITIVE_FLAG) != 0u) {
    return input.background.color0;
  }

  Quad quad = quads[input.quad_id];
  if (quad.pad[2] != 0u) {
      float4 ink = input.background.color0;
      ink.a *= braille_coverage(quad, input.position.xy);
      return ink;
  }
    float4 background = background_color(input.background, quad.background,
                                       quad.bounds, input.position.xy);
  bool unrounded = !has_rounded_corners(quad.corner_radii);

  float2 size = float2(quad.bounds.size.width, quad.bounds.size.height);
  float2 half_size = size / 2.0;
  float2 point = input.position.xy - float2(quad.bounds.origin.x, quad.bounds.origin.y);
  float2 center_to_point = point - half_size;

  // Signed distance field threshold for inclusion of pixels. 0.5 is the
  // minimum distance between the center of the pixel and the edge.
  const float antialias_threshold = 0.5;

  // Radius of the nearest corner
  float corner_radius = pick_corner_radius(center_to_point, quad.corner_radii);

  // Width of the nearest borders
  float2 border = float2(
    center_to_point.x < 0.0 ? quad.border_widths.left : quad.border_widths.right,
    center_to_point.y < 0.0 ? quad.border_widths.top : quad.border_widths.bottom
  );

  // 0-width borders are reduced so that `inner_sdf >= antialias_threshold`.
  // The purpose of this is to not draw antialiasing pixels in this case.
  float2 reduced_border = float2(
    border.x == 0.0 ? -antialias_threshold : border.x,
    border.y == 0.0 ? -antialias_threshold : border.y);

  // Vector from the corner of the quad bounds to the point, after mirroring
  // the point into the bottom right quadrant. Both components are <= 0.
  float2 corner_to_point = fabs(center_to_point) - half_size;

  // Vector from the point to the center of the rounded corner's circle, also
  // mirrored into bottom right quadrant.
  float2 corner_center_to_point = corner_to_point + corner_radius;

  // Whether the nearest point on the circular border is rounded (also used by dashed borders).
  bool is_near_rounded_corner =
    corner_center_to_point.x >= 0.0 &&
    corner_center_to_point.y >= 0.0;

  // Continuous superellipse corners extend smoothly along the straight edge so curvature
  // eases in without shrinking the diagonal corner profile.
  float2 corner_spec = continuous_corner_spec(corner_radius, half_size, quad.corner_shape);
  float eff_corner_radius = corner_spec.x;
  float corner_exponent = corner_spec.y;
  float2 corner_sdf_point = corner_to_point + eff_corner_radius;
  bool is_near_contour_corner =
    corner_sdf_point.x >= 0.0 &&
    corner_sdf_point.y >= 0.0;

  // Vector from straight border inner corner to point.
  //
  // 0-width borders are turned into width -1 so that inner_sdf is > 1.0 near
  // the border. Without this, antialiasing pixels would be drawn.
  float2 straight_border_inner_corner_to_point = corner_to_point + reduced_border;

  // Whether the point is beyond the inner edge of the straight border
  bool is_beyond_inner_straight_border =
    straight_border_inner_corner_to_point.x > 0.0 ||
    straight_border_inner_corner_to_point.y > 0.0;


  // Whether the point is far enough inside the quad, such that the pixels are
  // not affected by the straight border.
  bool is_within_inner_straight_border =
    straight_border_inner_corner_to_point.x < -antialias_threshold &&
    straight_border_inner_corner_to_point.y < -antialias_threshold;

  // Fast path for points that must be part of the background
  if (is_within_inner_straight_border && !is_near_contour_corner) {
    return background;
  }

  // Signed distance of the point to the outside edge of the quad's border
  float outer_sdf = quad_sdf_impl(corner_sdf_point, eff_corner_radius, quad.corner_shape,
                                  corner_exponent);

  // Approximate signed distance of the point to the inside edge of the quad's
  // border. It is negative outside this edge (within the border), and
  // positive inside.
  //
  // This is not always an accurate signed distance:
  // * The rounded portions with varying border width use an approximation of
  //   nearest-point-on-ellipse.
  // * When it is quickly known to be outside the edge, -1.0 is used.
  float inner_sdf = 0.0;
  if (corner_sdf_point.x <= 0.0 || corner_sdf_point.y <= 0.0) {
    // Fast paths for straight borders
    inner_sdf = -max(straight_border_inner_corner_to_point.x,
                     straight_border_inner_corner_to_point.y);
  } else if (is_beyond_inner_straight_border) {
    // Fast path for points that must be outside the inner edge
    inner_sdf = -1.0;
  } else if (reduced_border.x == reduced_border.y) {
    // Fast path for circular inner edge.
    inner_sdf = -(outer_sdf + reduced_border.x);
  } else {
    float2 ellipse_radii = max(float2(0.0), float2(eff_corner_radius) - reduced_border);
    inner_sdf = (quad.corner_shape != 0u && corner_exponent > 2.001)
            ? -superellipse_corner_sdf(corner_sdf_point, ellipse_radii, corner_exponent)
            : quarter_ellipse_sdf(corner_sdf_point, ellipse_radii);
  }

  // Negative when inside the border
  float border_sdf = max(inner_sdf, outer_sdf);

  float4 color = background;
  if (border_sdf < antialias_threshold) {
    float4 border_color = input.border_color;

    // Dashed border logic when border_style == 1
    if (quad.border_style == 1) {
      // Position along the perimeter in "dash space", where each dash
      // period has length 1
      float t = 0.0;

      // Total number of dash periods, so that the dash spacing can be
      // adjusted to evenly divide it
      float max_t = 0.0;

      // Border width is proportional to dash size. This is the behavior
      // used by browsers, but also avoids dashes from different segments
      // overlapping when dash size is smaller than the border width.
      //
      // Dash pattern: (2 * border width) dash, (1 * border width) gap
      const float dash_length_per_width = 2.0;
      const float dash_gap_per_width = 1.0;
      const float dash_period_per_width = dash_length_per_width + dash_gap_per_width;

      // Since the dash size is determined by border width, the density of
      // dashes varies. Multiplying a pixel distance by this returns a
      // position in dash space - it has units (dash period / pixels). So
      // a dash velocity of (1 / 10) is 1 dash every 10 pixels.
      float dash_velocity = 0.0;

      // Dividing this by the border width gives the dash velocity
      const float dv_numerator = 1.0 / dash_period_per_width;

      if (unrounded) {
        // When corners aren't rounded, the dashes are separately laid
        // out on each straight line, rather than around the whole
        // perimeter. This way each line starts and ends with a dash.
        bool is_horizontal = corner_center_to_point.x < corner_center_to_point.y;

        // Choosing the right border width for dashed borders.
        // TODO: A better solution exists taking a look at the whole file.
        // this does not fix single dashed borders at the corners
        float2 dashed_border = float2(
        fmax(quad.border_widths.bottom, quad.border_widths.top),
        fmax(quad.border_widths.right, quad.border_widths.left));

        float border_width = is_horizontal ? dashed_border.x : dashed_border.y;
        dash_velocity = dv_numerator / border_width;
        t = is_horizontal ? point.x : point.y;
        t *= dash_velocity;
        max_t = is_horizontal ? size.x : size.y;
        max_t *= dash_velocity;
      } else {
        // When corners are rounded, the dashes are laid out clockwise
        // around the whole perimeter.

        float r_tr = quad.corner_radii.top_right;
        float r_br = quad.corner_radii.bottom_right;
        float r_bl = quad.corner_radii.bottom_left;
        float r_tl = quad.corner_radii.top_left;

        float w_t = quad.border_widths.top;
        float w_r = quad.border_widths.right;
        float w_b = quad.border_widths.bottom;
        float w_l = quad.border_widths.left;

        // Straight side dash velocities
        float dv_t = w_t <= 0.0 ? 0.0 : dv_numerator / w_t;
        float dv_r = w_r <= 0.0 ? 0.0 : dv_numerator / w_r;
        float dv_b = w_b <= 0.0 ? 0.0 : dv_numerator / w_b;
        float dv_l = w_l <= 0.0 ? 0.0 : dv_numerator / w_l;

        // Straight side lengths in dash space
        float s_t = (size.x - r_tl - r_tr) * dv_t;
        float s_r = (size.y - r_tr - r_br) * dv_r;
        float s_b = (size.x - r_br - r_bl) * dv_b;
        float s_l = (size.y - r_bl - r_tl) * dv_l;

        float corner_dash_velocity_tr = corner_dash_velocity(dv_t, dv_r);
        float corner_dash_velocity_br = corner_dash_velocity(dv_b, dv_r);
        float corner_dash_velocity_bl = corner_dash_velocity(dv_b, dv_l);
        float corner_dash_velocity_tl = corner_dash_velocity(dv_t, dv_l);

        // Corner lengths in dash space
        float c_tr = r_tr * (M_PI_F / 2.0) * corner_dash_velocity_tr;
        float c_br = r_br * (M_PI_F / 2.0) * corner_dash_velocity_br;
        float c_bl = r_bl * (M_PI_F / 2.0) * corner_dash_velocity_bl;
        float c_tl = r_tl * (M_PI_F / 2.0) * corner_dash_velocity_tl;

        // Cumulative dash space upto each segment
        float upto_tr = s_t;
        float upto_r = upto_tr + c_tr;
        float upto_br = upto_r + s_r;
        float upto_b = upto_br + c_br;
        float upto_bl = upto_b + s_b;
        float upto_l = upto_bl + c_bl;
        float upto_tl = upto_l + s_l;
        max_t = upto_tl + c_tl;

        if (is_near_rounded_corner) {
          float radians = atan2(corner_center_to_point.y, corner_center_to_point.x);
          float corner_t = radians * corner_radius;

          if (center_to_point.x >= 0.0) {
            if (center_to_point.y < 0.0) {
              dash_velocity = corner_dash_velocity_tr;
              // Subtracted because radians is pi/2 to 0 when
              // going clockwise around the top right corner,
              // since the y axis has been flipped
              t = upto_r - corner_t * dash_velocity;
            } else {
              dash_velocity = corner_dash_velocity_br;
              // Added because radians is 0 to pi/2 when going
              // clockwise around the bottom-right corner
              t = upto_br + corner_t * dash_velocity;
            }
          } else {
            if (center_to_point.y >= 0.0) {
              dash_velocity = corner_dash_velocity_bl;
              // Subtracted because radians is pi/1 to 0 when
              // going clockwise around the bottom-left corner,
              // since the x axis has been flipped
              t = upto_l - corner_t * dash_velocity;
            } else {
              dash_velocity = corner_dash_velocity_tl;
              // Added because radians is 0 to pi/2 when going
              // clockwise around the top-left corner, since both
              // axis were flipped
              t = upto_tl + corner_t * dash_velocity;
            }
          }
        } else {
          // Straight borders
          bool is_horizontal = corner_center_to_point.x < corner_center_to_point.y;
          if (is_horizontal) {
            if (center_to_point.y < 0.0) {
              dash_velocity = dv_t;
              t = (point.x - r_tl) * dash_velocity;
            } else {
              dash_velocity = dv_b;
              t = upto_bl - (point.x - r_bl) * dash_velocity;
            }
          } else {
            if (center_to_point.x < 0.0) {
              dash_velocity = dv_l;
              t = upto_tl - (point.y - r_tl) * dash_velocity;
            } else {
              dash_velocity = dv_r;
              t = upto_r + (point.y - r_tr) * dash_velocity;
            }
          }
        }
      }

      float dash_length = dash_length_per_width / dash_period_per_width;
      float desired_dash_gap = dash_gap_per_width / dash_period_per_width;

      // Straight borders should start and end with a dash, so max_t is
      // reduced to cause this.
      max_t -= unrounded ? dash_length : 0.0;
      if (max_t >= 1.0) {
        // Adjust dash gap to evenly divide max_t
        float dash_count = floor(max_t);
        float dash_period = max_t / dash_count;
        border_color.a *= dash_alpha(t, dash_period, dash_length, dash_velocity,
                                     antialias_threshold);
      } else if (unrounded) {
        // When there isn't enough space for the full gap between the
        // two start / end dashes of a straight border, reduce gap to
        // make them fit.
        float dash_gap = max_t - dash_length;
        if (dash_gap > 0.0) {
          float dash_period = dash_length + dash_gap;
          border_color.a *= dash_alpha(t, dash_period, dash_length, dash_velocity,
                                       antialias_threshold);
        }
      }
    }

    border_color.a *= saturate(antialias_threshold - inner_sdf);
    color = over(background, border_color);
  }

  return color * float4(1.0, 1.0, 1.0, saturate(antialias_threshold - outer_sdf));
}

// Returns the dash velocity of a corner given the dash velocity of the two
// sides, by returning the slower velocity (larger dashes).
//
// Since 0 is used for dash velocity when the border width is 0 (instead of
// +inf), this returns the other dash velocity in that case.
//
// An alternative to this might be to appropriately interpolate the dash
// velocity around the corner, but that seems overcomplicated.
float corner_dash_velocity(float dv1, float dv2) {
  if (dv1 == 0.0) {
    return dv2;
  } else if (dv2 == 0.0) {
    return dv1;
  } else {
    return min(dv1, dv2);
  }
}

// Returns alpha used to render antialiased dashes.
// `t` is within the dash when `fmod(t, period) < length`.
float dash_alpha(
    float t, float period, float length, float dash_velocity,
    float antialias_threshold) {
  float half_period = period / 2.0;
  float half_length = length / 2.0;
  // Value in [-half_period, half_period]
  // The dash is in [-half_length, half_length]
  float centered = fmod(t + half_period - half_length, period) - half_period;
  // Signed distance for the dash, negative values are inside the dash
  float signed_distance = abs(centered) - half_length;
  // Antialiased alpha based on the signed distance
  return saturate(antialias_threshold - signed_distance / dash_velocity);
}

// This approximates distance to the nearest point to a quarter ellipse in a way
// that is sufficient for anti-aliasing when the ellipse is not very eccentric.
// The components of `point` are expected to be positive.
//
// Negative on the outside and positive on the inside.
float quarter_ellipse_sdf(float2 point, float2 radii) {
  // Scale the space to treat the ellipse like a unit circle
  float2 circle_vec = point / radii;
  float unit_circle_sdf = length(circle_vec) - 1.0;
  // Approximate up-scaling of the length by using the average of the radii.
  //
  // TODO: A better solution would be to use the gradient of the implicit
  // function for an ellipse to approximate a scaling factor.
  return unit_circle_sdf * (radii.x + radii.y) * -0.5;
}

struct OpaqueQuadFragmentInput {
  float4 position [[position]];
  float4 color [[flat]];
};

vertex OpaqueQuadFragmentInput opaque_quad_vertex(
    uint vertex_id [[vertex_id]], uint instance_id [[instance_id]],
    constant Quad *quads [[buffer(QuadInputIndex_Quads)]],
    constant uint *quad_count [[buffer(QuadInputIndex_QuadCount)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float *depth_scale [[buffer(GlobalInputIndex_DepthScale)]]) {
  uint quad_id = *quad_count - 1u - instance_id;
  Quad quad = quads[quad_id];
  if (!is_opaque_rectangle(quad)) {
    return OpaqueQuadFragmentInput{CULLED_POSITION, float4(0.)};
  }

  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  ClippedVertex clipped =
      clip_to_mask(unit_vertex, quad.bounds, quad.content_mask.bounds);
  float4 device_position =
      to_device_position_impl(clipped.position, viewport_size);
  device_position.z = quad_depth(quad_id, *depth_scale);
  return OpaqueQuadFragmentInput{device_position,
                                 hsla_to_rgba(quad.background.solid)};
}

fragment float4 opaque_quad_fragment(OpaqueQuadFragmentInput input
                                     [[stage_in]]) {
  return input.color;
}

struct PreparedBlurredRoundedRect {
  float4 shape;
  float4 r1;
  float4 exponent;
  float4 scale;
};

struct ShadowFragmentInput {
  float4 position [[position]];
  float4 color [[flat]];
  uint shadow_id [[flat]];
  float4 blur_shape [[flat]];
  float4 blur_r1 [[flat]];
  float4 blur_exponent [[flat]];
  float4 blur_scale [[flat]];
};

float erf7(float x) {
  x = clamp(x, -10., 10.) * (2. / sqrt(M_PI_F));
  float xx = x * x;
  x = x + (0.24295 + (0.03395 + 0.0104 * xx) * xx) * (x * xx);
  return x / sqrt(1. + x * x);
}

// Raph Levien's blurred rounded rectangle approximation, whose blur s is sigma * sqrt(2):
// https://raphlinus.github.io/graphics/2020/04/21/blurred-rounded-rects.html
PreparedBlurredRoundedRect prepare_blurred_rounded_rect(float2 size, Corners_ScaledPixels corner_radii, float sigma, uint corner_shape) {
  float s = max(sigma * sqrt(2.), 1e-6);
  float s_inv = 1. / s;
  float min_edge = min(size.x, size.y);
  float r_max = 0.5 * min_edge;
  float2 tl = continuous_corner_spec(corner_radii.top_left, 0.5 * size, corner_shape);
  float2 tr = continuous_corner_spec(corner_radii.top_right, 0.5 * size, corner_shape);
  float2 br = continuous_corner_spec(corner_radii.bottom_right, 0.5 * size, corner_shape);
  float2 bl = continuous_corner_spec(corner_radii.bottom_left, 0.5 * size, corner_shape);
  float4 radii = float4(tl.x, tr.x, br.x, bl.x);
  float4 powers = float4(tl.y, tr.y, br.y, bl.y);
  float4 r0 = min(sqrt(radii * radii + 1.15 * 1.15 * s * s), r_max);
  float4 r1 = min(sqrt(radii * radii + 4. * s * s), r_max);

  float2 half_extent = 0.5 * s_inv * size;
  float delta = 1.25 * s * (exp(-half_extent.x * half_extent.x) - exp(-half_extent.y * half_extent.y));
  float2 adjusted_size = float2(size.x + min(delta, 0.), size.y - max(delta, 0.));
  float4 peak = s_inv * 0.5 * (max(adjusted_size.x, adjusted_size.y) - 0.5 * radii);

  PreparedBlurredRoundedRect output;
  output.shape = float4(0.5 * adjusted_size, s_inv, min_edge);
  output.r1 = r1;
  // As the blur grows beyond the corner, fade its superellipse back to the round kernel.
  output.exponent = 2.0 + 2.0 * (r1 - r0) / max(r0, 1e-6)
      + (powers - 2.0) * radii * radii / (radii * radii + 4.0 * s * s);
  output.scale = 0.5 * float4(erf7(peak.x), erf7(peak.y), erf7(peak.z), erf7(peak.w));
  return output;
}

float pick_corner(float2 center_to_point, float4 values) {
  Corners_ScaledPixels corners = {values.x, values.y, values.z, values.w};
  return pick_corner_radius(center_to_point, corners);
}

float blurred_rounded_rect(float2 center_to_point, PreparedBlurredRoundedRect prepared) {
  float r1 = pick_corner(center_to_point, prepared.r1);
  float exponent = pick_corner(center_to_point, prepared.exponent);
  float scale = pick_corner(center_to_point, prepared.scale);
  float s_inv = prepared.shape.z;
  float min_edge = prepared.shape.w;

  float2 p0 = abs(center_to_point) - (prepared.shape.xy - r1);
  float2 p1 = max(p0, 0.);
  float d_pos;
  if (p1.x > 0. && p1.y > 0.) {
    d_pos = pow(pow(p1.x, exponent) + pow(p1.y, exponent), 1. / exponent);
  } else {
    d_pos = p1.x + p1.y;
  }

  float d_neg = min(max(p0.x, p0.y), 0.);
  float d = d_pos + d_neg - r1;
  return scale * (erf7(s_inv * (min_edge + d)) - erf7(s_inv * d));
}

vertex ShadowFragmentInput shadow_vertex(
    uint vertex_id [[vertex_id]], uint shadow_id [[instance_id]],
    constant Shadow *shadows [[buffer(ShadowInputIndex_Shadows)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  Shadow shadow = shadows[shadow_id];

  ClippedVertex clipped =
      clip_to_mask(unit_vertex, shadow.bounds, shadow.content_mask.bounds);
  float4 device_position =
      to_device_position_impl(clipped.position, viewport_size);
  float4 color = hsla_to_rgba(shadow.color);
  PreparedBlurredRoundedRect blur = prepare_blurred_rounded_rect(
      float2(shadow.element_bounds.size.width, shadow.element_bounds.size.height),
      shadow.corner_radii, shadow.blur_radius, shadow.corner_shape);

  return ShadowFragmentInput{
      device_position,
      color,
      shadow_id,
      blur.shape,
      blur.r1,
      blur.exponent,
      blur.scale};
}

fragment float4 shadow_fragment(ShadowFragmentInput input [[stage_in]],
                                constant Shadow *shadows
                                [[buffer(ShadowInputIndex_Shadows)]]) {
  Shadow shadow = shadows[input.shadow_id];

  float alpha;
  if (shadow.blur_radius == 0.) {
    float distance = quad_sdf(input.position.xy, shadow.element_bounds,
                              shadow.corner_radii, shadow.corner_shape);
    alpha = saturate(0.5 - distance);
  } else {
    float2 origin = float2(shadow.element_bounds.origin.x, shadow.element_bounds.origin.y);
    float2 size = float2(shadow.element_bounds.size.width, shadow.element_bounds.size.height);
    float2 center = origin + size / 2.;
    PreparedBlurredRoundedRect blur = {input.blur_shape, input.blur_r1,
                                       input.blur_exponent, input.blur_scale};
    alpha = blurred_rounded_rect(input.position.xy - center, blur);
  }

  if (shadow.inset != 0u) {
    // The inset shadow is the complement of the (blurred) hole rect, clipped to the element.
    // `saturate(0.5 - d)` gives a 1-pixel antialiased edge: d <= -0.5 -> 1, d >= 0.5 -> 0.
    alpha = 1. - alpha;
    float element_distance =
        quad_sdf(input.position.xy, shadow.bounds, shadow.element_corner_radii, shadow.corner_shape);
    alpha *= saturate(0.5 - element_distance);
  }

  return input.color * float4(1., 1., 1., alpha);
}

struct UnderlineFragmentInput {
  float4 position [[position]];
  float4 color [[flat]];
  uint underline_id [[flat]];
};

vertex UnderlineFragmentInput underline_vertex(
    uint vertex_id [[vertex_id]], uint underline_id [[instance_id]],
    constant Underline *underlines [[buffer(UnderlineInputIndex_Underlines)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  Underline underline = underlines[underline_id];
  ClippedVertex clipped = clip_to_mask(unit_vertex, underline.bounds,
                                       underline.content_mask.bounds);
  float4 device_position =
      to_device_position_impl(clipped.position, viewport_size);
  float4 color = hsla_to_rgba(underline.color);
  return UnderlineFragmentInput{
      device_position,
      color,
      underline_id | (underline.wavy == 0u ? SIMPLE_PRIMITIVE_FLAG : 0u)};
}

fragment float4 underline_fragment(UnderlineFragmentInput input [[stage_in]],
                                   constant Underline *underlines
                                   [[buffer(UnderlineInputIndex_Underlines)]]) {
  const float WAVE_FREQUENCY = 2.0;
  const float WAVE_HEIGHT_RATIO = 0.8;

  if ((input.underline_id & SIMPLE_PRIMITIVE_FLAG) != 0u) {
    return input.color;
  }

  Underline underline = underlines[input.underline_id];
  float half_thickness = underline.thickness * 0.5;
  float2 origin =
      float2(underline.bounds.origin.x, underline.bounds.origin.y);

  float2 st = ((input.position.xy - origin) / underline.bounds.size.height) -
              float2(0., 0.5);
  float frequency = (M_PI_F * WAVE_FREQUENCY * underline.thickness) / underline.bounds.size.height;
  float amplitude = (underline.thickness * WAVE_HEIGHT_RATIO) / underline.bounds.size.height;

  float sine = sin(st.x * frequency) * amplitude;
  float dSine = cos(st.x * frequency) * amplitude * frequency;
  float distance = (st.y - sine) / sqrt(1. + dSine * dSine);
  float distance_in_pixels = distance * underline.bounds.size.height;
  float distance_from_top_border = distance_in_pixels - half_thickness;
  float distance_from_bottom_border = distance_in_pixels + half_thickness;
  float alpha = saturate(
      0.5 - max(-distance_from_bottom_border, distance_from_top_border));
  return input.color * float4(1., 1., 1., alpha);
}

struct MonochromeSpriteFragmentInput {
  float4 position [[position]];
  float2 tile_position;
  float4 color [[flat]];
  float4 clip_distance;
  float coverage_exponent [[flat]];
};

vertex MonochromeSpriteFragmentInput monochrome_sprite_vertex(
    uint vertex_id [[vertex_id]], uint sprite_id [[instance_id]],
    constant MonochromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *atlas_size
    [[buffer(SpriteInputIndex_AtlasTextureSize)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  MonochromeSprite sprite = sprites[sprite_id];
  float4 device_position =
      to_device_position_transformed(unit_vertex, sprite.bounds, sprite.transformation, viewport_size);
  float4 clip_distance = distance_from_clip_rect_transformed(unit_vertex, sprite.bounds,
                                                 sprite.content_mask.bounds, sprite.transformation);
  float2 tile_position = to_tile_position(unit_vertex, sprite.tile, atlas_size);
  float4 color = hsla_to_rgba(sprite.color);
  float coverage_exponent = 1.0;
  if (sprite.enhance_glyph_edges != 0 && color.a == 1.0) {
    float luma = dot(color.rgb, float3(0.2126, 0.7152, 0.0722));
    if (sprite.enhance_glyph_edges == 1) {
      // Dark glyphs on opaque light backgrounds.
      coverage_exponent = mix(0.84, 1.0, smoothstep(0.0, 0.2, luma));
    } else if (sprite.enhance_glyph_edges == 2) {
      // Bright glyphs on opaque dark backgrounds: compensate for sRGB alpha
      // blending attenuating anti-aliased edge coverage without thickening dim text.
      coverage_exponent = mix(1.0, 0.88, smoothstep(0.3, 0.85, luma));
    }
  }
  return MonochromeSpriteFragmentInput{
      device_position,
      tile_position,
      color,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w},
      coverage_exponent};
}

fragment float4 monochrome_sprite_fragment(
    MonochromeSpriteFragmentInput input [[stage_in]],
    constant MonochromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    texture2d<float> atlas_texture [[texture(SpriteInputIndex_AtlasTexture)]]) {
  if (any(input.clip_distance < float4(0.0))) {
    return float4(0.0);
  }

  constexpr sampler atlas_texture_sampler(mag_filter::linear,
                                          min_filter::linear);
  float4 sample =
      atlas_texture.sample(atlas_texture_sampler, input.tile_position);
  float4 color = input.color;
  // Keep text opacity independent of the antialiasing coverage adjustment.
  float coverage = sample.a;
  if (input.coverage_exponent < 1.0) {
    coverage = pow(coverage, input.coverage_exponent);
  }
  color.a *= coverage;
  return color;
}

struct PolychromeSpriteFragmentInput {
  float4 position [[position]];
  float2 tile_position;
  uint sprite_id [[flat]];
  float opacity [[flat]];
};

vertex PolychromeSpriteFragmentInput polychrome_sprite_vertex(
    uint vertex_id [[vertex_id]], uint sprite_id [[instance_id]],
    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *atlas_size
    [[buffer(SpriteInputIndex_AtlasTextureSize)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  PolychromeSprite sprite = sprites[sprite_id];
  ClippedVertex clipped =
      clip_to_mask(unit_vertex, sprite.bounds, sprite.content_mask.bounds);
  float4 device_position =
      to_device_position_impl(clipped.position, viewport_size);
  float2 tile_position =
      to_tile_position(clipped.unit_vertex, sprite.tile, atlas_size);
  bool simple =
      !has_rounded_corners(sprite.corner_radii) && sprite.grayscale == 0u;
  return PolychromeSpriteFragmentInput{
      device_position,
      tile_position,
      sprite_id | (simple ? SIMPLE_PRIMITIVE_FLAG : 0u),
      sprite.opacity};
}

fragment float4 polychrome_sprite_fragment(
    PolychromeSpriteFragmentInput input [[stage_in]],
    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    texture2d<float> atlas_texture [[texture(SpriteInputIndex_AtlasTexture)]]) {
  constexpr sampler atlas_texture_sampler(mag_filter::linear,
                                          min_filter::linear);
  float4 color =
      atlas_texture.sample(atlas_texture_sampler, input.tile_position);
  if ((input.sprite_id & SIMPLE_PRIMITIVE_FLAG) != 0u) {
    return float4(color.rgb, color.a * input.opacity);
  }

  PolychromeSprite sprite = sprites[input.sprite_id];
  if (sprite.grayscale) {
    float grayscale = 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    color.r = grayscale;
    color.g = grayscale;
    color.b = grayscale;
  }
  float distance =
      quad_sdf(input.position.xy, sprite.bounds, sprite.corner_radii, sprite.corner_shape);
  color.a *= input.opacity * saturate(0.5 - distance);
  return color;
}

struct PathTileFragmentInput {
  float4 position [[position]];
  uint tile_id [[flat]];
  float4 curve_box [[flat]];
  PreparedBackground background;
};

vertex PathTileFragmentInput path_tile_vertex(
    uint vertex_id [[vertex_id]], uint tile_id [[instance_id]],
    constant PathTile *tiles [[buffer(PathTileInputIndex_Tiles)]],
    constant PathPaint *paints [[buffer(PathTileInputIndex_Paints)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]]) {
  PathTile tile = tiles[tile_id];
  PathPaint paint = paints[tile.paint];

  float2 mask_top_left = float2(paint.content_mask.bounds.origin.x,
                                paint.content_mask.bounds.origin.y);
  float2 mask_bottom_right =
      mask_top_left + float2(paint.content_mask.bounds.size.width,
                             paint.content_mask.bounds.size.height);
  float2 top_left = clamp(float2(tile.top_left.x, tile.top_left.y),
                          mask_top_left, mask_bottom_right);
  float2 bottom_right = clamp(float2(tile.bottom_right.x, tile.bottom_right.y),
                              top_left, mask_bottom_right);
  float2 position =
      float2((vertex_id & 1u) != 0u ? bottom_right.x : top_left.x,
             (vertex_id & 2u) != 0u ? bottom_right.y : top_left.y);

  return PathTileFragmentInput{
      to_device_position_impl(position, viewport_size),
      tile_id,
      float4(tile.curves_top_left.x, tile.curves_top_left.y,
             tile.curves_bottom_right.x, tile.curves_bottom_right.y),
      prepare_background(paint.color)};
}

// Solves a*t^2 + b*t + c = 0 for the root in [0, 1] on a monotone piece.
float monotone_quadratic_root(float a, float b, float c, float direction) {
  float discriminant = max(b * b - 4.0 * a * c, 0.0);
  float denominator = b + direction * sqrt(discriminant);
  if (denominator == 0.0) {
    return 0.0;
  }
  return saturate(-2.0 * c / denominator);
}

// Coverage estimate adapted from https://github.com/EricLengyel/Slug/blob/be3c13eb7d63f9e8aa5c583e42d92c374cb91d98/SlugPixelShader.hlsl
// Copyright (c) 2017 Eric Lengyel.
// Licensed under the MIT license.

// Accumulates the curve's winding along the pixel's leftward and upward rays.
// Like Slug, a crossing within half a pixel of the center counts fractionally.
void add_curve_winding(PathCurve curve, float2 center, thread float2 &winding,
                       thread float2 &weight) {
  float2 p0 = float2(curve.p0.x, curve.p0.y);
  float2 p1 = float2(curve.p1.x, curve.p1.y);
  float2 a = float2(curve.a.x, curve.a.y);
  float2 b = float2(curve.b.x, curve.b.y);
  float min_x = min(p0.x, p1.x);
  float max_x = max(p0.x, p1.x);

  if (p0.y <= center.y && center.y < p1.y) {
    if (max_x <= center.x - 0.5) {
      winding.x += curve.sign;
    } else {
      float t = monotone_quadratic_root(a.y, b.y, p0.y - center.y, 1.0);
      float x = (a.x * t + b.x) * t + p0.x;
      float distance = center.x - x;
      winding.x += curve.sign * saturate(distance + 0.5);
      weight.x = max(weight.x, saturate(1.0 - 2.0 * abs(distance)));
    }
  }

  if (min_x <= center.x && center.x < max_x) {
    float direction = p1.x > p0.x ? 1.0 : -1.0;
    if (p1.y <= center.y - 0.5) {
      winding.y -= curve.sign * direction;
    } else if (p0.y < center.y + 0.5) {
      float t = monotone_quadratic_root(a.x, b.x, p0.x - center.x, direction);
      float y = (a.y * t + b.y) * t + p0.y;
      float distance = center.y - y;
      winding.y -= curve.sign * direction * saturate(distance + 0.5);
      weight.y = max(weight.y, saturate(1.0 - 2.0 * abs(distance)));
    }
  }
}

// The backdrop gives the unlisted curves' winding along a leftward ray from
// the tile's reference corner. We need it at the current pixel, along both
// leftward and upward rays. Because paths are closed, chains of unlisted
// curves can only begin or end where a listed curve does. So, we can compute
// the winding at the current pixel by correcting the backdrop for each listed
// endpoint between its ray and the pixel.
void correct_for_endpoint(float2 endpoint, float step, float2 reference,
                          float2 center, thread float2 &winding) {
  if (endpoint.x <= reference.x) {
    winding.x -= step * (float(endpoint.y <= center.y) -
                         float(endpoint.y <= reference.y));
  }
  if (endpoint.y <= reference.y && endpoint.x <= center.x) {
    winding.y += step;
  }
}

fragment float4 path_tile_fragment(
    PathTileFragmentInput input [[stage_in]],
    constant PathTile *tiles [[buffer(PathTileInputIndex_Tiles)]],
    constant PathCurve *curves [[buffer(PathTileInputIndex_Curves)]],
    constant PathPaint *paints [[buffer(PathTileInputIndex_Paints)]]) {
  float2 center = floor(input.position.xy) + 0.5;
  if (input.background.tag == 0u &&
      (any(center < input.curve_box.xy) || any(center > input.curve_box.zw))) {
    return input.background.color0;
  }
  PathTile tile = tiles[input.tile_id];
  PathPaint paint = paints[tile.paint];
  float2 reference = float2(tile.reference.x, tile.reference.y);

  float2 winding = float2(float(tile.backdrop));
  float2 weight = float2(0.0);
  for (uint i = 0u; i < tile.curve_count; i++) {
    PathCurve curve = curves[tile.curve_start + i];
    float2 p0 = float2(curve.p0.x, curve.p0.y);
    float2 p1 = float2(curve.p1.x, curve.p1.y);
    if (min(p0.x, p1.x) >= center.x + 0.5) {
      break;
    }
    if (p0.y < center.y + 0.5) {
      add_curve_winding(curve, center, winding, weight);
      correct_for_endpoint(p0, curve.sign, reference, center, winding);
      correct_for_endpoint(p1, -curve.sign, reference, center, winding);
    }
  }

  // Weight the winding computed by each ray by its nearest crossing's distance
  // from the pixel center, using Slug's technique.
  float coverage =
      max(abs(dot(winding, weight)) / max(weight.x + weight.y, 1.0 / 65536.0),
          min(abs(winding.x), abs(winding.y)));
  coverage = paint.even_odd != 0u
                 ? 1.0 - abs(1.0 - fract(coverage * 0.5) * 2.0)
                 : saturate(coverage);

  if (coverage == 0.0) {
    return float4(0.0);
  }

  float4 color = background_color(input.background, paint.color,
                                  paint.bounds, input.position.xy);
  return float4(color.rgb, color.a * coverage);
}

struct SurfaceVertexOutput {
  float4 position [[position]];
  float2 texture_position;
  float opacity;
  uint bgra [[flat]];
  float2 sample_size;
};

struct SurfaceFragmentInput {
  float4 position [[position]];
  float2 texture_position;
  float opacity;
  uint bgra [[flat]];
  float2 sample_size;
};

vertex SurfaceVertexOutput surface_vertex(
    uint vertex_id [[vertex_id]], uint surface_id [[instance_id]],
    constant SurfaceBounds *surfaces [[buffer(SurfaceInputIndex_Surfaces)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *texture_size
    [[buffer(SurfaceInputIndex_TextureSize)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  SurfaceBounds surface = surfaces[surface_id];
  ClippedVertex clipped =
      clip_to_mask(unit_vertex, surface.bounds, surface.content_mask.bounds);
  float4 device_position =
      to_device_position_impl(clipped.position, viewport_size);
  // Rotate after clipping, in the coordinate space of the original surface.
  float2 texture_position = clipped.unit_vertex;
  float2 sample_size = float2(surface.sample_size.width, surface.sample_size.height);
  if (surface.rotation == 90u) {
    texture_position = float2(clipped.unit_vertex.y, 1.0 - clipped.unit_vertex.x);
  } else if (surface.rotation == 180u) {
    texture_position = 1.0 - clipped.unit_vertex;
  } else if (surface.rotation == 270u) {
    texture_position = float2(1.0 - clipped.unit_vertex.y, clipped.unit_vertex.x);
  }
  if (surface.rotation == 90u || surface.rotation == 270u) {
    sample_size = sample_size.yx;
  }
  return SurfaceVertexOutput{
      device_position, texture_position, surface.opacity, surface.bgra, sample_size};
}

float4 sample_video_surface(texture2d<float> texture, float2 uv, float2 sample_size) {
  constexpr sampler linear_sampler(mag_filter::linear, min_filter::linear, address::clamp_to_edge);
  if (all(sample_size >= float2(texture.get_width(), texture.get_height()))) {
    return texture.sample(linear_sampler, uv);
  }
  // Reconstruct the requested output grid on the GPU, including explicit resolution limits.
  float2 grid = uv * sample_size - 0.5;
  float2 base = (floor(grid) + 0.5) / sample_size;
  float2 step = 1.0 / sample_size;
  float2 fraction = fract(grid);
  float4 top = mix(texture.sample(linear_sampler, base),
                   texture.sample(linear_sampler, base + float2(step.x, 0)), fraction.x);
  float4 bottom = mix(texture.sample(linear_sampler, base + float2(0, step.y)),
                      texture.sample(linear_sampler, base + step), fraction.x);
  return mix(top, bottom, fraction.y);
}

fragment float4 surface_fragment(SurfaceFragmentInput input [[stage_in]],
                                 texture2d<float> y_texture
                                 [[texture(SurfaceInputIndex_YTexture)]],
                                 texture2d<float> cb_cr_texture
                                 [[texture(SurfaceInputIndex_CbCrTexture)]]) {
  constexpr sampler texture_sampler(mag_filter::linear, min_filter::linear);
  if (input.bgra != 0u) {
    float4 color = sample_video_surface(y_texture, input.texture_position, input.sample_size);
    color.a *= input.opacity;
    return color;
  }
  const float4x4 ycbcrToRGBTransform =
      float4x4(float4(+1.0000f, +1.0000f, +1.0000f, +0.0000f),
               float4(+0.0000f, -0.3441f, +1.7720f, +0.0000f),
               float4(+1.4020f, -0.7141f, +0.0000f, +0.0000f),
               float4(-0.7010f, +0.5291f, -0.8860f, +1.0000f));
  float4 ycbcr = float4(
      y_texture.sample(texture_sampler, input.texture_position).r,
      cb_cr_texture.sample(texture_sampler, input.texture_position).rg, 1.0);

  float4 color = ycbcrToRGBTransform * ycbcr;
  color.a *= input.opacity;
  return color;
}

struct NativeViewVertexOutput {
  float4 position [[position]];
};

vertex NativeViewVertexOutput native_view_vertex(
    uint vertex_id [[vertex_id]], uint native_view_id [[instance_id]],
    constant SurfaceBounds *native_views [[buffer(SurfaceInputIndex_Surfaces)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  SurfaceBounds native_view = native_views[native_view_id];
  ClippedVertex clipped = clip_to_mask(unit_vertex, native_view.bounds,
                                       native_view.content_mask.bounds);
  return NativeViewVertexOutput{
      to_device_position_impl(clipped.position, viewport_size)};
}

// The pipeline does not blend, so this erases what was drawn beneath the view.
fragment float4 native_view_fragment(NativeViewVertexOutput input [[stage_in]]) {
  return float4(0.);
}

float4 hsla_to_rgba(Hsla hsla) {
  float h = hsla.h * 6.0; // Now, it's an angle but scaled in [0, 6) range
  float s = hsla.s;
  float l = hsla.l;
  float a = hsla.a;

  float c = (1.0 - fabs(2.0 * l - 1.0)) * s;
  float x = c * (1.0 - fabs(fmod(h, 2.0) - 1.0));
  float m = l - c / 2.0;

  float r = 0.0;
  float g = 0.0;
  float b = 0.0;

  if (h >= 0.0 && h < 1.0) {
    r = c;
    g = x;
    b = 0.0;
  } else if (h >= 1.0 && h < 2.0) {
    r = x;
    g = c;
    b = 0.0;
  } else if (h >= 2.0 && h < 3.0) {
    r = 0.0;
    g = c;
    b = x;
  } else if (h >= 3.0 && h < 4.0) {
    r = 0.0;
    g = x;
    b = c;
  } else if (h >= 4.0 && h < 5.0) {
    r = x;
    g = 0.0;
    b = c;
  } else {
    r = c;
    g = 0.0;
    b = x;
  }

  float4 rgba;
  rgba.x = (r + m);
  rgba.y = (g + m);
  rgba.z = (b + m);
  rgba.w = a;
  return rgba;
}

float3 srgb_to_linear(float3 color) {
  return pow(color, float3(2.2));
}

float3 linear_to_srgb(float3 color) {
  return pow(color, float3(1.0 / 2.2));
}

// Converts a sRGB color to the Oklab color space.
// Reference: https://bottosson.github.io/posts/oklab/#converting-from-linear-srgb-to-oklab
float4 srgb_to_oklab(float4 color) {
  // Convert non-linear sRGB to linear sRGB
  color = float4(srgb_to_linear(color.rgb), color.a);

  float l = 0.4122214708 * color.r + 0.5363325363 * color.g + 0.0514459929 * color.b;
  float m = 0.2119034982 * color.r + 0.6806995451 * color.g + 0.1073969566 * color.b;
  float s = 0.0883024619 * color.r + 0.2817188376 * color.g + 0.6299787005 * color.b;

  float l_ = pow(l, 1.0/3.0);
  float m_ = pow(m, 1.0/3.0);
  float s_ = pow(s, 1.0/3.0);

  return float4(
   	0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
   	1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
   	0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
   	color.a
  );
}

// Converts an Oklab color to the sRGB color space.
float4 oklab_to_srgb(float4 color) {
  float l_ = color.r + 0.3963377774 * color.g + 0.2158037573 * color.b;
  float m_ = color.r - 0.1055613458 * color.g - 0.0638541728 * color.b;
  float s_ = color.r - 0.0894841775 * color.g - 1.2914855480 * color.b;

  float l = l_ * l_ * l_;
  float m = m_ * m_ * m_;
  float s = s_ * s_ * s_;

  float3 linear_rgb = float3(
   	4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
   	-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
   	-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
  );

  // Convert linear sRGB to non-linear sRGB
  return float4(linear_to_srgb(linear_rgb), color.a);
}

float4 to_device_position_impl(float2 position,
                               constant Size_DevicePixels *input_viewport_size) {
  float2 viewport_size = float2((float)input_viewport_size->width,
                                (float)input_viewport_size->height);
  float2 device_position =
      position / viewport_size * float2(2., -2.) + float2(-1., 1.);
  return float4(device_position, 0., 1.);
}

float4 to_device_position(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          constant Size_DevicePixels *input_viewport_size) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);
  return to_device_position_impl(position, input_viewport_size);
}

float4 to_device_position_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          TransformationMatrix transformation,
                          constant Size_DevicePixels *input_viewport_size) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);

  // Apply the transformation matrix to the position via matrix multiplication.
  float2 transformed_position = float2(0, 0);
  transformed_position[0] = position[0] * transformation.rotation_scale[0][0] + position[1] * transformation.rotation_scale[0][1];
  transformed_position[1] = position[0] * transformation.rotation_scale[1][0] + position[1] * transformation.rotation_scale[1][1];

  // Add in the translation component of the transformation matrix.
  transformed_position[0] += transformation.translation[0];
  transformed_position[1] += transformation.translation[1];

  float2 viewport_size = float2((float)input_viewport_size->width,
                                (float)input_viewport_size->height);
  float2 device_position =
      transformed_position / viewport_size * float2(2., -2.) + float2(-1., 1.);
  return float4(device_position, 0., 1.);
}


float2 to_tile_position(float2 unit_vertex, AtlasTile tile,
                        constant Size_DevicePixels *atlas_size) {
  float2 tile_origin = float2(tile.bounds.origin.x, tile.bounds.origin.y);
  float2 tile_size = float2(tile.bounds.size.width, tile.bounds.size.height);
  return (tile_origin + unit_vertex * tile_size) /
         float2((float)atlas_size->width, (float)atlas_size->height);
}

// Selects corner radius based on quadrant.
float pick_corner_radius(float2 center_to_point, Corners_ScaledPixels corner_radii) {
  if (center_to_point.x < 0.) {
    if (center_to_point.y < 0.) {
      return corner_radii.top_left;
    } else {
      return corner_radii.bottom_left;
    }
  } else {
    if (center_to_point.y < 0.) {
      return corner_radii.top_right;
    } else {
      return corner_radii.bottom_right;
    }
  }
}

inline float safe_pow(float x, float e) {
    return x > 1e-6 ? pow(max(x, 1e-6), e) : 0.0;
}

// Resolve effective corner box extension and superellipse exponent so continuous
// corners ease in from the straight edge and smoothly converge back to a circle
// as the available straight span approaches zero.
float2 continuous_corner_spec(float corner_radius, float2 half_size, uint corner_shape) {
    if (corner_shape == 0u || corner_radius <= 0.0) {
        return float2(corner_radius, 2.0);
    }
    float max_radius = min(half_size.x, half_size.y);
    float scale = max_radius / corner_radius;
    float blend = clamp((scale - 1.0) / 0.5, 0.0, 1.0);
    float extension = mix(1.0, 1.5, blend);
    float exponent = mix(2.0, 4.0, blend);
    return float2(corner_radius * extension, exponent);
}

// Gradient-normalized superellipse signed distance in the positive corner quadrant.
float superellipse_corner_sdf(float2 p, float2 radii, float exponent) {
    if (radii.x <= 0.0001 || radii.y <= 0.0001) {
        float2 d_box = p - max(radii, float2(0.0, 0.0));
        return length(max(d_box, float2(0.0, 0.0))) + min(0.0, max(d_box.x, d_box.y));
    }
    float2 u = p / radii;
    float m = max(u.x, u.y);
    if (m <= 1e-5) {
        return -min(radii.x, radii.y);
    }
    float2 w = u / m;
    float sum = safe_pow(w.x, exponent) + safe_pow(w.y, exponent);
    float s = m * pow(max(sum, 1.0), 1.0 / exponent);
    float2 ratio = u / max(s, 1e-5);
    float2 grad = float2(
        safe_pow(ratio.x, exponent - 1.0) / radii.x,
        safe_pow(ratio.y, exponent - 1.0) / radii.y
    );
    float grad_len = max(length(grad), 1e-5);
    return (s - 1.0) / grad_len;
}

// Signed distance of the point to the quad's border - positive outside the
// border, and negative inside.
float quad_sdf(float2 point, Bounds_ScaledPixels bounds,
               Corners_ScaledPixels corner_radii, uint corner_shape) {
    float2 half_size = float2(bounds.size.width, bounds.size.height) / 2.0;
    float2 center = float2(bounds.origin.x, bounds.origin.y) + half_size;
    float2 center_to_point = point - center;
    float corner_radius = pick_corner_radius(center_to_point, corner_radii);
    float2 corner_spec = continuous_corner_spec(corner_radius, half_size, corner_shape);
    float eff_corner_radius = corner_spec.x;
    float corner_exponent = corner_spec.y;
    float2 corner_to_point = fabs(center_to_point) - half_size;
    float2 corner_center_to_point = corner_to_point + eff_corner_radius;
    return quad_sdf_impl(corner_center_to_point, eff_corner_radius, corner_shape, corner_exponent);
}

// Implementation of quad signed distance field
float quad_sdf_impl(float2 corner_center_to_point, float corner_radius, uint corner_shape,
                    float exponent) {
    if (corner_shape != 0u && exponent > 2.001 && corner_radius > 0.0 &&
        min(corner_center_to_point.x, corner_center_to_point.y) > 0.0) {
        return superellipse_corner_sdf(corner_center_to_point,
                                       float2(corner_radius, corner_radius), exponent);
    }
    if (corner_radius == 0.0) {
        // Fast path for unrounded corners
        return max(corner_center_to_point.x, corner_center_to_point.y);
    } else {
        // Signed distance of the point from a quad that is inset by corner_radius
        // It is negative inside this quad, and positive outside
        float signed_distance_to_inset_quad =
            // 0 inside the inset quad, and positive outside
            length(max(float2(0.0), corner_center_to_point)) +
            // 0 outside the inset quad, and negative inside
            min(0.0, max(corner_center_to_point.x, corner_center_to_point.y));

        return signed_distance_to_inset_quad - corner_radius;
    }
}

// A standard gaussian function, used for weighting samples
float gaussian(float x, float sigma) {
  return exp(-(x * x) / (2. * sigma * sigma)) / (sqrt(2. * M_PI_F) * sigma);
}

float4 distance_from_clip_rect(float2 unit_vertex, Bounds_ScaledPixels bounds,
                               Bounds_ScaledPixels clip_bounds) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);
  return float4(position.x - clip_bounds.origin.x,
                clip_bounds.origin.x + clip_bounds.size.width - position.x,
                position.y - clip_bounds.origin.y,
                clip_bounds.origin.y + clip_bounds.size.height - position.y);
}

ClippedVertex clip_to_mask(float2 unit_vertex, Bounds_ScaledPixels bounds,
                           Bounds_ScaledPixels mask) {
  float2 bounds_origin = float2(bounds.origin.x, bounds.origin.y);
  float2 bounds_size = float2(bounds.size.width, bounds.size.height);
  float2 mask_origin = float2(mask.origin.x, mask.origin.y);
  float2 mask_size = float2(mask.size.width, mask.size.height);
  float2 origin = max(bounds_origin, mask_origin);
  float2 corner = min(bounds_origin + bounds_size, mask_origin + mask_size);
  float2 size = max(corner - origin, float2(0.));

  ClippedVertex result;
  result.position = origin + unit_vertex * size;
  result.unit_vertex = (result.position - bounds_origin) / bounds_size;
  return result;
}

float4 distance_from_clip_rect_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                               Bounds_ScaledPixels clip_bounds, TransformationMatrix transformation) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);
  float2 transformed_position = float2(0, 0);
  transformed_position[0] = position[0] * transformation.rotation_scale[0][0] + position[1] * transformation.rotation_scale[0][1];
  transformed_position[1] = position[0] * transformation.rotation_scale[1][0] + position[1] * transformation.rotation_scale[1][1];
  transformed_position[0] += transformation.translation[0];
  transformed_position[1] += transformation.translation[1];

  return float4(transformed_position.x - clip_bounds.origin.x,
                clip_bounds.origin.x + clip_bounds.size.width - transformed_position.x,
                transformed_position.y - clip_bounds.origin.y,
                clip_bounds.origin.y + clip_bounds.size.height - transformed_position.y);
}

float4 over(float4 below, float4 above) {
  float alpha = above.a + below.a * (1.0 - above.a);
  float3 premultiplied =
      above.rgb * above.a + below.rgb * below.a * (1.0 - above.a);
  return float4(premultiplied / (alpha == 0.0 ? 1.0 : alpha), alpha);
}

PreparedBackground prepare_background(Background background) {
  PreparedBackground prepared;
  prepared.tag = background.tag;
  prepared.color1 = float4(0.0);

  if (background.tag == 1u || background.tag == 4u || background.tag == 5u) {
    prepared.color0 = hsla_to_rgba(background.colors[0].color);
    prepared.color1 = hsla_to_rgba(background.colors[1].color);
    // Interpolating in Oklab means converting the endpoints once rather
    // than at every stop evaluation.
    if (background.color_space == 1u) {
      prepared.color0 = srgb_to_oklab(prepared.color0);
      prepared.color1 = srgb_to_oklab(prepared.color1);
    }
  } else {
    prepared.color0 = hsla_to_rgba(background.solid);
  }

  return prepared;
}

// Ordered (Bayer 4x4) dither threshold, remapped to [-1, +1].
float dither_offset(float2 position) {
  uint2 cell = uint2(position) & uint2(3u);
  uint z = cell.x ^ cell.y;
  uint threshold = ((z & 1u) << 3) | ((cell.y & 1u) << 2) | (z & 2u) |
                   ((cell.y & 2u) >> 1);
  return (float(threshold) + 0.5) * (1.0 / 8.0) - 1.0;
}

float mineral_noise(float2 cell) {
  uint2 p = uint2(floor(cell));
  uint h = p.x * 0x9e3779b9u ^ p.y * 0x85ebca6bu;
  h ^= h >> 16;
  h *= 0x7feb352du;
  h ^= h >> 15;
  return float(h & 0xffffu) / 65535.0;
}

float4 background_color(PreparedBackground prepared, Background background,
                        Bounds_ScaledPixels bounds, float2 position) {
  float4 color = prepared.color0;
  if (prepared.tag == 0u) {
    return color;
  }

  float2 origin = float2(bounds.origin.x, bounds.origin.y);
  float2 size = float2(bounds.size.width, bounds.size.height);

  switch (prepared.tag) {
    case 1: {
      // -90 degrees to match the CSS gradient angle.
      float radians = (fmod(background.gradient_angle_or_pattern_height, 360.0) - 90.0) *
                      (M_PI_F / 180.0);
      float2 direction = float2(cos(radians), sin(radians));

      // Expand the short side to be the same as the long side
      if (size.x > size.y) {
        direction.y *= size.y / size.x;
      } else {
        direction.x *= size.x / size.y;
      }

      float extent = abs(direction.x) > abs(direction.y) ? size.x : size.y;
      float direction_length = length(direction);
      float span = background.colors[1].percentage - background.colors[0].percentage;
      // The half-extent term is exactly half of `extent`, so the
      // position-independent part reduces to this.
      float offset = 0.5 - background.colors[0].percentage;

      // t = dot(position - center, gradient.xy) + gradient.z
      float3 gradient = float3(0.0);
      if (direction_length != 0.0 && extent != 0.0) {
        if (span == 0.0) {
          const float STEP = 1e30;
          gradient = float3(direction / (direction_length * extent) * STEP, offset * STEP);
        } else {
          gradient = float3(direction / (direction_length * extent * span), offset / span);
        }
      }
      float2 center = origin + size * 0.5;
      float t = saturate(dot(position - center, gradient.xy) + gradient.z);
      color = mix(prepared.color0, prepared.color1, t);
      if (background.color_space == 1u) {
        color = oklab_to_srgb(color);
      }

      // Dither to reduce banding in gradients (especially dark/alpha).
      float dither = dither_offset(position);
      color.rgb += dither * 1.0 / 255.0;
      color.a += dither * 1.5 / 255.0;
      break;
    }
    case 2: {
      float pattern_height_encoded = background.gradient_angle_or_pattern_height;
      float pattern_width = (pattern_height_encoded / 65535.0) / 255.0;
      float pattern_interval = fmod(pattern_height_encoded, 65535.0) / 255.0;
      float pattern_height = pattern_width + pattern_interval;
      // Only the rotated x coordinate is used, and multiplying by the
      // rotation reduces it to dot(v, float2(cos a, sin a)).
      float stripe_angle = M_PI_F / 4.0;
      float2 stripe_direction = float2(cos(stripe_angle), sin(stripe_angle));
      float pattern_period = pattern_height * sin(stripe_angle);
      float threshold = pattern_period * (pattern_width / pattern_height) / 2.0;
      float pattern = fmod(dot(position - origin, stripe_direction), pattern_period);
      float distance = min(pattern, pattern_period - pattern) - threshold;
      color.a *= saturate(0.5 - distance);
      break;
    }
    case 3: {
      // checkerboard
      float cell_size = background.gradient_angle_or_pattern_height;
      float2 relative_position = position - origin;
      float x_index = floor(relative_position.x / cell_size);
      float y_index = floor(relative_position.y / cell_size);
      color.a *= saturate(fmod(x_index + y_index, 2.0));
      break;
    }
    case 5: {
      // The quad already clips the silhouette. Trace the local track rather than
      // interrupting the render pass to read the framebuffer for every small lens.
      float unit = max(0.5, 0.5 * min(size.x, size.y));
      float2 extent = size * (0.5 / unit);
      float2 p = (position - origin) / unit - extent;
      float r = background.colors[0].percentage;
      float band = background.colors[1].percentage;
      float2 q = abs(p) - extent + float2(r, r);
      float2 arc = max(q, float2(0.0, 0.0));
      float depth = r - length(arc) - min(max(q.x, q.y), 0.0);
      float2 slope = arc + max(abs(p) - extent + float2(0.36, 0.36), float2(0.0, 0.0));
      float2 n = sign(p) * slope / max(length(slope), 0.001);
      float rim = 1.0 - smoothstep(0.0, 0.36, depth);
      float ray_y = p.y - n.y * (0.22 * rim);
      float rail = saturate((band - abs(ray_y)) * unit + 0.5) * step(0.001, band);
      float tint = 0.14 + 0.19 * rim + 0.24 * rail;
      float4 pigment = mix(prepared.color0, prepared.color1, tint);
      float4 base = background.color_space == 1 ? oklab_to_srgb(pigment) : pigment;
      float facing = dot(n, float2(-0.48, -0.877));
      float ridge = 1.0 - smoothstep(0.0, max(0.12, 1.35 / unit), depth);
      float sheen = 0.045 * (1.0 - ray_y) + ridge * (0.14 + 0.48 * max(facing, 0.0));
      float shade = 1.0 - (0.16 + 0.12 * max(-facing, 0.0)) * rim * (1.0 - ridge);
      float3 lit = mix(base.rgb * shade, float3(1.0, 1.0, 1.0), saturate(sheen));
      color = float4(lit, base.a);
      break;
    }
    case 4: {
        float2 local = position - float2(bounds.origin.x, bounds.origin.y);
        float2 uv = local / float2(bounds.size.width, bounds.size.height);
        float grain_size = background.gradient_angle_or_pattern_height;
        float roughness = background.colors[0].percentage;
        float phase = background.colors[1].percentage;
        float grain = mineral_noise(local / grain_size);
        float field = mineral_noise(local / (grain_size * 12.0));
        float sheen = pow(sin(uv.x * 3.0 + uv.y * 1.7 + phase) * 0.5 + 0.5, 5.0);
        float4 mixed = mix(prepared.color0, prepared.color1, field * 0.7 + grain * 0.3);
        color = background.color_space == 1 ? oklab_to_srgb(mixed) : mixed;
        color.a *= min(1.0, 0.08 + grain * roughness * 0.80 + sheen * background.solid.h * 0.38);
        break;
    }
  }

  return color;
}

// --- blur --- //
//
// Shared by backdrop (`backdrop-filter`) and content (`filter`) blur. Three passes:
// downsample (full -> half res), separable gaussian (run twice), and a composite that
// samples the blurred texture into a rounded rectangle. `BlurParams` is supplied via
// `setFragmentBytes`/`setVertexBytes` and mirrors the Rust `BlurUniform` struct exactly.
//
// Buffer/texture indices (raw, matching gpui_macos::metal_renderer::BlurInputIndex):
//   buffer(0) = unit vertices, buffer(1) = BlurParams, buffer(2) = viewport size
//   texture(0) = source

struct BlurParams {
  Bounds_ScaledPixels bounds;
  Bounds_ScaledPixels content_mask;
  Corners_ScaledPixels corner_radii;
  float2 direction;
  float sigma;
  float opacity;
  float tap_count;
  float clip_rounded;
  // 1.0 = snapped 2:1 box downsample (anchor the half-res grid to a fixed 2px grid at the origin
  // so a stationary element blurs identically at every window size); 0.0 = 1:1 copy (scene blit).
  float downsample;
  // Spacing between taps in pixels (gaussian passes only); >1 lets `tap_count` taps span very
  // large radii without truncating the gaussian.
  float tap_step;
  uint corner_shape;
  float panel_edge;
  uint panel_accent;
  uint corner_shape_padding;
  float bloom_intensity;
  float crt_curvature;
  float crt_scanlines;
  float crt_collapse;
  float4 lens_rect;
  float4 lens_tint;
};

struct BlurVertexOutput {
  float4 position [[position]];
  float2 uv;
};

vertex BlurVertexOutput blur_fullscreen_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(0)]]) {
  float2 uv = unit_vertices[unit_vertex_id];
  BlurVertexOutput out;
  out.position = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
  out.uv = uv;
  return out;
}

fragment float4 blur_downsample_fragment(
    BlurVertexOutput input [[stage_in]],
    texture2d<float> source [[texture(0)]],
    constant BlurParams &params [[buffer(1)]]) {
  constexpr sampler s(mag_filter::linear, min_filter::linear);
  if (params.lens_rect.z > 0.0) {
    return source.read(uint2(params.lens_rect.xy + input.position.xy));
  }
  if (params.downsample > 0.5) {
    // Snapped 2:1 box downsample. Half-res texel `px` samples source at full-res coordinate
    // 2*px + 1 (the boundary between source texels 2*px and 2*px+1), so one bilinear tap averages
    // exactly that pair. Anchored to the origin and independent of the viewport size, so an element
    // at fixed pixels blurs identically at every window size — otherwise the implicit floor(W/2)
    // grid stretches and the halo wobbles by ~1px on resize. Uses the source's own dimensions
    // because this pass binds the half-res target size as the viewport.
    float2 dst = floor(input.position.xy);
    float2 src_size = float2(float(source.get_width()), float(source.get_height()));
    float2 src_uv = (dst * 2.0 + 1.0) / src_size;
    float4 sample = source.sample(s, src_uv);
    if (params.bloom_intensity > 0.001) {
      // Bright & vivid-chroma extraction for subtle OLED bloom: keeps bright syntax colors
      // glowing while keeping dark backgrounds and muted grey text completely clean.
      float luma = dot(sample.rgb, float3(0.2126, 0.7152, 0.0722));
      float cmax = max(sample.r, max(sample.g, sample.b));
      float cmin = min(sample.r, min(sample.g, sample.b));
      float chroma = cmax - cmin;
      float energy = max(luma * 0.88 + chroma * 0.85, chroma * 1.15);
      float weight = smoothstep(0.30, 0.82, energy);
      return float4(sample.rgb * weight, sample.a * weight);
    }
    return sample;
  }
  // 1:1 copy at matching resolution (used to blit the offscreen scene into the drawable).
  return source.sample(s, input.uv);
}

fragment float4 blur_fragment(
    BlurVertexOutput input [[stage_in]],
    texture2d<float> source [[texture(0)]],
    constant BlurParams &params [[buffer(1)]]) {
  constexpr sampler s(mag_filter::linear, min_filter::linear);
  int taps = int(params.tap_count);
  float4 color = float4(0.0);
  float weight_sum = 0.0;
  for (int i = -taps; i <= taps; i++) {
    float offset = float(i) * params.tap_step;
    float w = gaussian(offset, params.sigma);
    color += source.sample(s, input.uv + params.direction * offset) * w;
    weight_sum += w;
  }
  return color / max(weight_sum, 1e-5);
}

struct BlurCompositeVertexOutput {
  float4 position [[position]];
  float clip_distance [[clip_distance]][4];
};

struct BlurCompositeFragmentInput {
  float4 position [[position]];
};

vertex BlurCompositeVertexOutput blur_composite_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(0)]],
    constant BlurParams &params [[buffer(1)]],
    constant Size_DevicePixels *viewport_size [[buffer(2)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  BlurCompositeVertexOutput out;
  out.position = to_device_position(unit_vertex, params.bounds, viewport_size);
  float4 clip = distance_from_clip_rect(unit_vertex, params.bounds, params.content_mask);
  out.clip_distance[0] = clip.x;
  out.clip_distance[1] = clip.y;
  out.clip_distance[2] = clip.z;
  out.clip_distance[3] = clip.w;
  return out;
}

fragment float4 blur_composite_fragment(
    BlurCompositeFragmentInput input [[stage_in]],
    texture2d<float> source [[texture(0)]],
    texture2d<float> bloom_source [[texture(1)]],
    constant BlurParams &params [[buffer(1)]],
    constant Size_DevicePixels *viewport_size [[buffer(2)]]) {
  constexpr sampler s(mag_filter::linear, min_filter::linear);
  float dist = quad_sdf(input.position.xy, params.bounds, params.corner_radii, params.corner_shape);
  float coverage = params.clip_rounded > 0.5 ? saturate(0.5 - dist) : 1.0;

  if (params.bloom_intensity > 0.001 || params.crt_curvature > 0.001 ||
      params.crt_scanlines > 0.001 || params.crt_collapse > 0.001) {
    float2 rect_size = max(float2(params.bounds.size.width, params.bounds.size.height), float2(1.0));
    float2 rect_origin = float2(params.bounds.origin.x, params.bounds.origin.y);
    float2 local_uv = (input.position.xy - rect_origin) / rect_size;
    float2 full_size = float2(float(source.get_width()), float(source.get_height()));
    float2 bloom_half_size = float2(float(bloom_source.get_width()), float(bloom_source.get_height()));

    // Stage 1: CRT power-off beam collapse (vertical line -> center phosphor dot -> fade).
    float collapse_mask = 1.0;
    float collapse_flash = 0.0;
    if (params.crt_collapse > 0.001) {
      float t = saturate(params.crt_collapse);
      float t1 = saturate(t / 0.52);
      float t2 = saturate((t - 0.52) / 0.34);
      float t3 = saturate((t - 0.86) / 0.14);
      float ease1 = t1 * t1 * (3.0 - 2.0 * t1);
      float ease2 = t2 * t2;
      float scale_y = mix(1.0, 0.008, ease1);
      float scale_x = mix(1.0, 0.008, ease2);
      float2 c_uv = (local_uv - 0.5) / float2(scale_x, scale_y) + 0.5;
      float2 edge_d = abs(c_uv - 0.5);
      float inside_beam =
          (1.0 - smoothstep(0.48, 0.54, edge_d.x)) * (1.0 - smoothstep(0.48, 0.54, edge_d.y));
      float beam_glow = exp(-abs(local_uv.y - 0.5) / max(scale_y * 0.9, 0.004)) *
                        exp(-abs(local_uv.x - 0.5) / max(scale_x * 0.9, 0.004));
      collapse_flash = (0.35 * ease1 + 0.95 * ease2) * (1.0 - t3) * beam_glow;
      collapse_mask = inside_beam * (1.0 - t3);
      local_uv = clamp(c_uv, 0.0, 1.0);
    }

    // Stage 2: Subtle CRT barrel curvature & rounded glass tube bezel.
    float2 centered = local_uv * 2.0 - 1.0;
    float bezel_mask = 1.0;
    if (params.crt_curvature > 0.001) {
      float r2 = dot(centered, centered);
      float2 warped = centered * (1.0 + params.crt_curvature * r2);
      local_uv = warped * 0.5 + 0.5;
      float2 oob = max(abs(warped) - 1.0, float2(0.0));
      bezel_mask = 1.0 - smoothstep(0.0, 0.012, length(oob));
      centered = warped;
    }

    // Stage 3: Pixel-crisp 1:1 terminal sample (with gentle edge RGB convergence shift in CRT).
    float2 sample_px = rect_origin + clamp(local_uv, 0.0, 1.0) * rect_size;
    float2 sharp_uv = clamp(sample_px / full_size, float2(0.0005), float2(0.9995));
    float4 sharp = source.sample(s, sharp_uv);
    if (params.crt_scanlines > 0.001) {
      float edge_factor = 0.25 + 0.75 * saturate(length(centered));
      float shift_x = (0.55 * params.crt_scanlines * edge_factor) / full_size.x;
      float r = source.sample(s, clamp(sharp_uv + float2(shift_x, 0.0), float2(0.0005), float2(0.9995))).r;
      float b = source.sample(s, clamp(sharp_uv - float2(shift_x, 0.0), float2(0.0005), float2(0.9995))).b;
      sharp = float4(r, sharp.g, b, sharp.a);
    }

    float3 rgb = sharp.rgb;

    // Stage 4: Subtle OLED bloom + micro warm-film halation.
    if (params.bloom_intensity > 0.001) {
      float2 bloom_uv = clamp(sample_px / (2.0 * bloom_half_size), float2(0.001), float2(0.999));
      float3 glow = bloom_source.sample(s, bloom_uv).rgb;
      float3 halation = glow * float3(1.05, 1.0, 0.97);
      rgb = saturate(rgb + halation * params.bloom_intensity * (1.0 - rgb * 0.42));
    }

    // Stage 5: Brightness-adaptive scanlines & soft CRT phosphor vignette.
    if (params.crt_scanlines > 0.001) {
      float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
      float scan = 0.5 - 0.5 * sin(sample_px.y * 1.5707963);
      float scan_depth = params.crt_scanlines * 0.14 * (1.0 - saturate(luma) * 0.55);
      float vignette = 1.0 - params.crt_scanlines * 0.18 * pow(saturate(length(centered) * 0.72), 2.2);
      rgb *= (1.0 - scan_depth * scan) * vignette;
    }

    rgb = saturate(rgb * bezel_mask * collapse_mask + float3(0.92, 0.97, 1.0) * collapse_flash);
    float out_alpha = max(sharp.a, saturate(collapse_flash));
    float a = coverage * params.opacity;
    return float4(rgb * a, out_alpha * a);
  }

  // Sample the half-res blur by screen position, on the SAME fixed 2:1 grid the snapped downsample
  // wrote (anchored at the origin, independent of viewport parity): 2 * the half-res texture size
  // maps screen pixel p to half-res texel p/2 at every window size, so it doesn't wobble on resize.
  float2 half_size = float2(float(source.get_width()), float(source.get_height()));
  // Clip-only groups retain full resolution; blurred groups use the fixed 2:1 grid.
  float source_scale = params.downsample > 0.5 ? 2.0 : 1.0;
  // Refract the existing frosted sample only at the panel rim. No sharp scene read.
  float2 sample_pos = input.position.xy;
  float rim_weight = 0.0;
  float reflection = 0.0;
  float edge_width = params.panel_edge;
  if (edge_width > 0.0 && dist > -edge_width) {
    float2 dims = float2(params.bounds.size.width, params.bounds.size.height);
    float2 p = input.position.xy - float2(params.bounds.origin.x, params.bounds.origin.y) - dims * 0.5;
    float2 gaps = dims * 0.5 - abs(p);
    float reach = min(gaps.x, gaps.y) + edge_width;
    float2 v = max(float2(0.0, 0.0), float2(reach, reach) - gaps);
    float2 normal = sign(p) * v / max(length(v), 0.001);
    float depth = saturate(-dist / edge_width);
    rim_weight = 1.0 - smoothstep(0.0, 1.0, depth);
    sample_pos -= normal * min(edge_width * 0.52, min(dims.x, dims.y) * 0.25) * rim_weight;
    float light = dot(normal, float2(-0.48, -0.877));
    float ridge = 1.0 - smoothstep(0.0, 0.36, depth);
    reflection = ridge * (0.11 + 0.31 * max(light, 0.0) + 0.12 * max(-light, 0.0));
  }
  float2 uv = sample_pos / (source_scale * half_size);
  float4 blurred = source.sample(s, uv);
  if (edge_width > 0.0) {
    float4 panel = mix(blurred, float4(params.lens_tint.rgb, 1.0), params.lens_tint.a * (1.0 - 0.36 * rim_weight));
    if (rim_weight > 0.0) {
      uint packed_rgb = params.panel_accent;
      float3 accent = float3(float((packed_rgb >> 16u) & 255u), float((packed_rgb >> 8u) & 255u), float(packed_rgb & 255u)) / 255.0;
      float3 shaded = mix(panel.rgb * 0.86, accent * panel.a, 0.30);
      float3 lit = mix(panel.rgb, shaded, rim_weight);
      panel = float4(mix(lit, float3(1.0, 1.0, 1.0) * panel.a, reflection), panel.a);
    }
    return panel * (coverage * params.opacity);
  }
  // The tint belongs to the parent, not a second layer over the refracted rim.
  if (params.lens_rect.z > 0.0) {
    float4 frost = mix(blurred, float4(params.lens_tint.rgb, 1.0), params.lens_tint.a);
    float2 pos = input.position.xy - params.lens_rect.xy;
    if (all(pos >= float2(0.0, 0.0)) && all(pos < params.lens_rect.zw)) {
      float2 centered = pos - params.lens_rect.zw * 0.5;
      float span = min(params.lens_rect.z, params.lens_rect.w);
      // Bend each axis independently so the bevels meet without rounding the silhouette.
      float2 edge = min(pos, params.lens_rect.zw - pos);
      float depth = min(edge.x, edge.y);
      float2 slope = smoothstep(float2(0.0, 0.0), float2(1.0, 1.0), edge / (0.18 * span));
      float2 bevel = float2(1.0, 1.0) - slope;
      float rim = max(bevel.x, bevel.y);
      float2 bend = sign(centered) * bevel;

      // Bend inward and constrain both bilinear taps to this crop: the rest of pong is stale.
      float2 guard = float2(0.5, 0.5);
      float2 ray = clamp(pos - bend * (span * 0.075), guard, params.lens_rect.zw - guard);
      float4 clear_sample = bloom_source.sample(s, ray / half_size, level(0.0));
      float4 body = mix(blurred, clear_sample, 0.08 + 0.82 * rim);
      float4 glass = mix(body, float4(params.lens_tint.rgb, 1.0), params.lens_tint.a * (0.86 - 0.66 * rim));

      // A narrow key light and weaker opposite reflection sit above a dark inner bevel.
      float facing = clamp(dot(bend, float2(-0.53, -0.848)), -1.0, 1.0);
      float ridge = 1.0 - smoothstep(0.0, max(1.4, span * 0.065), depth);
      float glint = ridge * (0.12 + 0.44 * max(facing, 0.0) + 0.20 * max(-facing, 0.0));
      float sheen = 0.055 - 0.065 * centered.y / span;
      float shade = 1.0 - 0.18 * rim * (1.0 - ridge);
      float3 lit = mix(glass.rgb * shade, float3(1.0, 1.0, 1.0) * glass.a, sheen + glint);
      frost = float4(lit, glass.a);
    }
    blurred = frost;
  }
  // The blurred sample is premultiplied (blurring against the transparent surround scales rgb with
  // the fading alpha), so output premultiplied and use a premultiplied-blend pipeline. A backdrop's
  // scene is opaque (so this replaces); a content-filter group is transparent outside its subtree
  // (so the target shows through there instead of darkening).
  float a = coverage * params.opacity;
  return float4(blurred.rgb * a, blurred.a * a);
}

bool has_rounded_corners(Corners_ScaledPixels corner_radii) {
  return corner_radii.top_left != 0.0 || corner_radii.top_right != 0.0 ||
         corner_radii.bottom_right != 0.0 || corner_radii.bottom_left != 0.0;
}

bool has_border(Edges_ScaledPixels border_widths) {
  return border_widths.top != 0.0 || border_widths.right != 0.0 ||
         border_widths.bottom != 0.0 || border_widths.left != 0.0;
}

bool is_shaped(Quad quad) {
  return has_rounded_corners(quad.corner_radii) || has_border(quad.border_widths);
}
