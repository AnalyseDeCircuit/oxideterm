#include "alpha_correction.hlsl"

cbuffer GlobalParams: register(b0) {
    float4 gamma_ratios;
    float2 global_viewport_size;
    float grayscale_enhanced_contrast;
    float subpixel_enhanced_contrast;
    uint is_bgr;
    uint3 global_pad;
};

cbuffer BatchParams: register(b1) {
    uint batch_start_index;
    uint3 batch_pad;
};

Texture2D<float4> t_sprite: register(t0);
SamplerState s_sprite: register(s0);

struct SubpixelSpriteFragmentOutput {
    float4 foreground : SV_Target0;
    float4 alpha : SV_Target1;
};

struct Bounds {
    float2 origin;
    float2 size;
};

struct Corners {
    float top_left;
    float top_right;
    float bottom_right;
    float bottom_left;
};

struct Edges {
    float top;
    float right;
    float bottom;
    float left;
};

struct Hsla {
    float h;
    float s;
    float l;
    float a;
};

struct LinearColorStop {
    Hsla color;
    float percentage;
};

struct Background {
    // 0u is Solid
    // 1u is LinearGradient
    // 2u is PatternSlash
    uint tag;
    // 0u is sRGB linear color
    // 1u is Oklab color
    uint color_space;
    Hsla solid;
    float gradient_angle_or_pattern_height;
    LinearColorStop colors[2];
    uint pad;
};

struct GradientColor {
  float4 solid;
  float4 color0;
  float4 color1;
};

struct AtlasTextureId {
    uint index;
    uint kind;
};

struct AtlasBounds {
    int2 origin;
    int2 size;
};

struct AtlasTile {
    AtlasTextureId texture_id;
    uint tile_id;
    uint padding;
    AtlasBounds bounds;
};

struct TransformationMatrix {
    float2x2 rotation_scale;
    float2 translation;
};

static const float M_PI_F = 3.141592653f;
static const float3 GRAYSCALE_FACTORS = float3(0.2126f, 0.7152f, 0.0722f);

float4 to_device_position_impl(float2 position) {
    float2 device_position = position / global_viewport_size * float2(2.0, -2.0) + float2(-1.0, 1.0);
    return float4(device_position, 0., 1.);
}

float4 to_device_position(float2 unit_vertex, Bounds bounds) {
    float2 position = unit_vertex * bounds.size + bounds.origin;
    return to_device_position_impl(position);
}

float4 distance_from_clip_rect_impl(float2 position, Bounds clip_bounds) {
    float2 tl = position - clip_bounds.origin;
    float2 br = clip_bounds.origin + clip_bounds.size - position;
    return float4(tl.x, br.x, tl.y, br.y);
}

float4 distance_from_clip_rect(float2 unit_vertex, Bounds bounds, Bounds clip_bounds) {
    float2 position = unit_vertex * bounds.size + bounds.origin;
    return distance_from_clip_rect_impl(position, clip_bounds);
}

float4 distance_from_clip_rect_transformed(float2 unit_vertex, Bounds bounds, Bounds clip_bounds, TransformationMatrix transformation) {
    float2 position = unit_vertex * bounds.size + bounds.origin;
    float2 transformed = mul(position, transformation.rotation_scale) + transformation.translation;
    return distance_from_clip_rect_impl(transformed, clip_bounds);
}

// Convert linear RGB to sRGB
float3 linear_to_srgb(float3 color) {
    return pow(color, float3(1.0 / 2.2, 1.0 / 2.2, 1.0 / 2.2));
}

// Convert sRGB to linear RGB
float3 srgb_to_linear(float3 color) {
    return pow(color, float3(2.2, 2.2, 2.2));
}

/// Hsla to linear RGBA conversion.
float4 hsla_to_rgba(Hsla hsla) {
    float h = hsla.h * 6.0; // Now, it's an angle but scaled in [0, 6) range
    float s = hsla.s;
    float l = hsla.l;
    float a = hsla.a;

    float c = (1.0 - abs(2.0 * l - 1.0)) * s;
    float x = c * (1.0 - abs(fmod(h, 2.0) - 1.0));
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

// This approximates the error function, needed for the gaussian integral
float2 erf(float2 x) {
    float2 s = sign(x);
    float2 a = abs(x);
    x = 1. + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    x *= x;
    return s - s / (x * x);
}

float safe_pow(float x, float e) {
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
    float extension = lerp(1.0, 1.5, blend);
    float exponent = lerp(2.0, 4.0, blend);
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

float blur_along_x(float x, float y, float sigma, float corner, float2 half_size, uint corner_shape) {
    float2 corner_spec = continuous_corner_spec(corner, half_size, corner_shape);
    float eff_corner = corner_spec.x;
    float n = corner_spec.y;
    float delta = min(half_size.y - eff_corner - abs(y), 0.);
    float curved = half_size.x - eff_corner + sqrt(max(0., eff_corner * eff_corner - delta * delta));
    if (corner_shape != 0u && eff_corner > 0.0 && n > 2.001) {
        float u = clamp(-delta / eff_corner, 0.0, 1.0);
        float rem = max(1.0 - safe_pow(u, n), 0.0);
        curved = half_size.x - eff_corner + eff_corner * safe_pow(rem, 1.0 / n);
    }
    float2 integral = 0.5 + 0.5 * erf((x + float2(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}

// A standard gaussian function, used for weighting samples
float gaussian(float x, float sigma) {
    return exp(-(x * x) / (2. * sigma * sigma)) / (sqrt(2. * M_PI_F) * sigma);
}

float4 over(float4 below, float4 above) {
    float4 result;
    float alpha = above.a + below.a * (1.0 - above.a);
    result.rgb = (above.rgb * above.a + below.rgb * below.a * (1.0 - above.a)) / alpha;
    result.a = alpha;
    return result;
}

float2 to_tile_position(float2 unit_vertex, AtlasTile tile) {
    float2 atlas_size;
    t_sprite.GetDimensions(atlas_size.x, atlas_size.y);
    return (float2(tile.bounds.origin) + unit_vertex * float2(tile.bounds.size)) / atlas_size;
}

// Selects corner radius based on quadrant.
float pick_corner_radius(float2 center_to_point, Corners corner_radii) {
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

float4 to_device_position_transformed(float2 unit_vertex, Bounds bounds,
                                      TransformationMatrix transformation) {
    float2 position = unit_vertex * bounds.size + bounds.origin;
    float2 transformed = mul(position, transformation.rotation_scale) + transformation.translation;
    float2 device_position = transformed / global_viewport_size * float2(2.0, -2.0) + float2(-1.0, 1.0);
    return float4(device_position, 0.0, 1.0);
}

// Implementation of quad signed distance field
float quad_sdf_impl(float2 corner_center_to_point, float corner_radius, uint corner_shape, float exponent) {
    if (corner_shape != 0u && exponent > 2.001 && corner_radius > 0.0 && min(corner_center_to_point.x, corner_center_to_point.y) > 0.0) {
        return superellipse_corner_sdf(corner_center_to_point, float2(corner_radius, corner_radius), exponent);
    }
    if (corner_radius == 0.0) {
        // Fast path for unrounded corners
        return max(corner_center_to_point.x, corner_center_to_point.y);
    } else {
        // Signed distance of the point from a quad that is inset by corner_radius
        // It is negative inside this quad, and positive outside
        float signed_distance_to_inset_quad =
            // 0 inside the inset quad, and positive outside
            length(max(float2(0.0, 0.0), corner_center_to_point)) +
            // 0 outside the inset quad, and negative inside
            min(0.0, max(corner_center_to_point.x, corner_center_to_point.y));

        return signed_distance_to_inset_quad - corner_radius;
    }
}

float quad_sdf(float2 pt, Bounds bounds, Corners corner_radii, uint corner_shape) {
    float2 half_size = bounds.size / 2.;
    float2 center = bounds.origin + half_size;
    float2 center_to_point = pt - center;
    float corner_radius = pick_corner_radius(center_to_point, corner_radii);
    float2 corner_spec = continuous_corner_spec(corner_radius, half_size, corner_shape);
    float eff_corner_radius = corner_spec.x;
    float corner_exponent = corner_spec.y;
    float2 corner_to_point = abs(center_to_point) - half_size;
    float2 corner_center_to_point = corner_to_point + eff_corner_radius;
    return quad_sdf_impl(corner_center_to_point, eff_corner_radius, corner_shape, corner_exponent);
}

GradientColor prepare_gradient_color(uint tag, uint color_space, Hsla solid, LinearColorStop colors[2]) {
    GradientColor output;
    if (tag == 0 || tag == 2 || tag == 3) {
        output.solid = hsla_to_rgba(solid);
    } else if (tag == 1 || tag == 4) {
        output.color0 = hsla_to_rgba(colors[0].color);
        output.color1 = hsla_to_rgba(colors[1].color);

        // Prepare color space in vertex for avoid conversion
        // in fragment shader for performance reasons
        if (color_space == 1) {
            // Oklab
            output.color0 = srgb_to_oklab(output.color0);
            output.color1 = srgb_to_oklab(output.color1);
        }
    }

    return output;
}

float2x2 rotate2d(float angle) {
    float s = sin(angle);
    float c = cos(angle);
    return float2x2(c, -s, s, c);
}

float mineral_noise(float2 cell) {
    uint2 p = (uint2)floor(cell);
    uint h = p.x * 0x9e3779b9u ^ p.y * 0x85ebca6bu;
    h ^= h >> 16;
    h *= 0x7feb352du;
    h ^= h >> 15;
    return float(h & 0xffffu) / 65535.0;
}

float4 gradient_color(Background background,
                      float2 position,
                      Bounds bounds,
                      float4 solid_color, float4 color0, float4 color1) {
    float4 color;

    switch (background.tag) {
        case 0:
            color = solid_color;
            break;
        case 1: {
            // -90 degrees to match the CSS gradient angle.
            float gradient_angle = background.gradient_angle_or_pattern_height;
            float radians = (fmod(gradient_angle, 360.0) - 90.0) * (M_PI_F / 180.0);
            float2 direction = float2(cos(radians), sin(radians));

            // Expand the short side to be the same as the long side
            if (bounds.size.x > bounds.size.y) {
                direction.y *= bounds.size.y / bounds.size.x;
            } else {
                direction.x *=  bounds.size.x / bounds.size.y;
            }

            // Get the t value for the linear gradient with the color stop percentages.
            float2 half_size = bounds.size * 0.5;
            float2 center = bounds.origin + half_size;
            float2 center_to_point = position - center;
            float t = dot(center_to_point, direction) / length(direction);
            // Check the direct to determine the use x or y
            if (abs(direction.x) > abs(direction.y)) {
                t = (t + half_size.x) / bounds.size.x;
            } else {
                t = (t + half_size.y) / bounds.size.y;
            }

            // Adjust t based on the stop percentages
            t = (t - background.colors[0].percentage)
                / (background.colors[1].percentage
                - background.colors[0].percentage);
            t = clamp(t, 0.0, 1.0);

            switch (background.color_space) {
                case 0:
                    color = lerp(color0, color1, t);
                    break;
                case 1: {
                    float4 oklab_color = lerp(color0, color1, t);
                    color = oklab_to_srgb(oklab_color);
                    break;
                }
            }

            // Dither to reduce banding in gradients (especially dark/alpha).
            // Triangular-distributed noise breaks up 8-bit quantization steps.
            // ±2/255 for RGB (enough for dark-on-dark compositing),
            // ±3/255 for alpha (needs more because alpha × dark color = tiny steps).
            {
                float2 seed = position * 0.6180339887; // golden ratio spread
                float r1 = frac(sin(dot(seed, float2(12.9898, 78.233))) * 43758.5453);
                float r2 = frac(sin(dot(seed, float2(39.3460, 11.135))) * 24634.6345);
                float tri = r1 + r2 - 1.0; // triangular PDF, range [-1, +1]
                color.rgb += tri * 2.0 / 255.0;
                color.a   += tri * 3.0 / 255.0;
            }

            break;
        }
        case 2: {
            float gradient_angle_or_pattern_height = background.gradient_angle_or_pattern_height;
            float pattern_width = (gradient_angle_or_pattern_height / 65535.0f) / 255.0f;
            float pattern_interval = fmod(gradient_angle_or_pattern_height, 65535.0f) / 255.0f;
            float pattern_height = pattern_width + pattern_interval;
            float stripe_angle = M_PI_F / 4.0;
            float pattern_period = pattern_height * sin(stripe_angle);
            float2x2 rotation = rotate2d(stripe_angle);
            float2 relative_position = position - bounds.origin;
            float2 rotated_point = mul(relative_position, rotation);
            float pattern = fmod(rotated_point.x, pattern_period);
            float distance = min(pattern, pattern_period - pattern) - pattern_period * (pattern_width / pattern_height) /  2.0f;
            color = solid_color;
            color.a *= saturate(0.5 - distance);
            break;
        }
        case 3: {
            // checkerboard
            float size = background.gradient_angle_or_pattern_height;
            float2 relative_position = position - bounds.origin;

            float x_index = floor(relative_position.x / size);
            float y_index = floor(relative_position.y / size);
            float should_be_colored = (x_index + y_index) % 2.0;

            color = solid_color;
            color.a *= saturate(should_be_colored);
            break;
        }
        case 4: {
            float2 local = position - bounds.origin;
            float2 uv = local / bounds.size;
            float grain_size = background.gradient_angle_or_pattern_height;
            float roughness = background.colors[0].percentage;
            float phase = background.colors[1].percentage;
            float grain = mineral_noise(local / grain_size);
            float field = mineral_noise(local / (grain_size * 12.0));
            float sheen = pow(sin(uv.x * 3.0 + uv.y * 1.7 + phase) * 0.5 + 0.5, 5.0);
            float4 mixed = lerp(color0, color1, field * 0.7 + grain * 0.3);
            color = background.color_space == 1 ? oklab_to_srgb(mixed) : mixed;
            color.a *= min(1.0, 0.08 + grain * roughness * 0.80 + sheen * background.solid.h * 0.38);
            break;
        }
    }

    return color;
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
    float antialias_threshold
) {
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
float quarter_ellipse_sdf(float2 pt, float2 radii) {
    // Scale the space to treat the ellipse like a unit circle
    float2 circle_vec = pt / radii;
    float unit_circle_sdf = length(circle_vec) - 1.0;
    // Approximate up-scaling of the length by using the average of the radii.
    //
    // TODO: A better solution would be to use the gradient of the implicit
    // function for an ellipse to approximate a scaling factor.
    return unit_circle_sdf * (radii.x + radii.y) * -0.5;
}

/*
**
**              Quads
**
*/

struct Quad {
    uint order;
    uint border_style;
    Bounds bounds;
    Bounds content_mask;
    Background background;
    Hsla border_color;
    Corners corner_radii;
    Edges border_widths;
    uint corner_shape;
    uint3 pad;
};

struct QuadVertexOutput {
    nointerpolation uint quad_id: TEXCOORD0;
    float4 position: SV_Position;
    nointerpolation float4 border_color: COLOR0;
    nointerpolation float4 background_solid: COLOR1;
    nointerpolation float4 background_color0: COLOR2;
    nointerpolation float4 background_color1: COLOR3;
    float4 clip_distance: SV_ClipDistance;
};

struct QuadFragmentInput {
    nointerpolation uint quad_id: TEXCOORD0;
    float4 position: SV_Position;
    nointerpolation float4 border_color: COLOR0;
    nointerpolation float4 background_solid: COLOR1;
    nointerpolation float4 background_color0: COLOR2;
    nointerpolation float4 background_color1: COLOR3;
};

StructuredBuffer<Quad> quads: register(t1);

QuadVertexOutput quad_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint quad_id = batch_start_index + instance_id;
    Quad quad = quads[quad_id];
    float4 device_position = to_device_position(unit_vertex, quad.bounds);

    GradientColor gradient = prepare_gradient_color(
        quad.background.tag,
        quad.background.color_space,
        quad.background.solid,
        quad.background.colors
    );
    float4 clip_distance = distance_from_clip_rect(unit_vertex, quad.bounds, quad.content_mask);
    float4 border_color = hsla_to_rgba(quad.border_color);

    QuadVertexOutput output;
    output.position = device_position;
    output.border_color = border_color;
    output.quad_id = quad_id;
    output.background_solid = gradient.solid;
    output.background_color0 = gradient.color0;
    output.background_color1 = gradient.color1;
    output.clip_distance = clip_distance;
    return output;
}

// OxideTerm modification: eight 2x4 masks share a quad. Prefix popcounts
// recover the exact snapped edges, including alternating fractional widths.
uint braille_edge(uint lane, uint base, uint wide) {
    return lane * base + countbits(wide & ((1u << lane) - 1u));
}

float braille_coverage(Quad quad, float2 position) {
    uint metrics = quad.pad[2];
    uint base = metrics & 255u;
    uint wide = (metrics >> 8u) & 255u;
    uint height = (metrics >> 16u) & 255u;
    uint side = metrics >> 24u;
    float2 local = position - quad.bounds.origin;
    uint2 p = uint2(local * (float(height) / quad.bounds.size.y));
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

float4 quad_fragment(QuadFragmentInput input): SV_Target {
    Quad quad = quads[input.quad_id];
    if (quad.pad[2] != 0u) {
        float4 ink = input.background_solid;
        ink.a *= braille_coverage(quad, input.position.xy);
        return ink;
    }
    float4 background_color = gradient_color(quad.background, input.position.xy, quad.bounds,
    input.background_solid, input.background_color0, input.background_color1);

    bool unrounded = quad.corner_radii.top_left == 0.0 &&
        quad.corner_radii.top_right == 0.0 &&
        quad.corner_radii.bottom_left == 0.0 &&
        quad.corner_radii.bottom_right == 0.0;

    // Fast path when the quad is not rounded and doesn't have any border
    if (quad.border_widths.top == 0.0 &&
        quad.border_widths.left == 0.0 &&
        quad.border_widths.right == 0.0 &&
        quad.border_widths.bottom == 0.0 &&
        unrounded) {
        return background_color;
    }

    float2 size = quad.bounds.size;
    float2 half_size = size / 2.;
    float2 the_point = input.position.xy - quad.bounds.origin;
    float2 center_to_point = the_point - half_size;

    // Signed distance field threshold for inclusion of pixels. 0.5 is the
    // minimum distance between the center of the pixel and the edge.
    const float antialias_threshold = 0.5;

    // Radius of the nearest corner
    float corner_radius = pick_corner_radius(center_to_point, quad.corner_radii);

    float2 border = float2(
        center_to_point.x < 0.0 ? quad.border_widths.left : quad.border_widths.right,
        center_to_point.y < 0.0 ? quad.border_widths.top : quad.border_widths.bottom
    );

    // 0-width borders are reduced so that `inner_sdf >= antialias_threshold`.
    // The purpose of this is to not draw antialiasing pixels in this case.
    float2 reduced_border = float2(
        border.x == 0.0 ? -antialias_threshold : border.x,
        border.y == 0.0 ? -antialias_threshold : border.y
    );

    // Vector from the corner of the quad bounds to the point, after mirroring
    // the point into the bottom right quadrant. Both components are <= 0.
    float2 corner_to_point = abs(center_to_point) - half_size;

    // Vector from the point to the center of the rounded corner's circle, also
    // mirrored into bottom right quadrant.
    float2 corner_center_to_point = corner_to_point + corner_radius;

    // Whether the nearest point on the circular border is rounded (also used by dashed borders)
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
        return background_color;
    }

    // Signed distance of the point to the outside edge of the quad's border
    float outer_sdf = quad_sdf_impl(corner_sdf_point, eff_corner_radius, quad.corner_shape, corner_exponent);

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
        float2 ellipse_radii = max(float2(0.0, 0.0), float2(eff_corner_radius, eff_corner_radius) - reduced_border);
        inner_sdf = (quad.corner_shape != 0u && corner_exponent > 2.001)
            ? -superellipse_corner_sdf(corner_sdf_point, ellipse_radii, corner_exponent)
            : quarter_ellipse_sdf(corner_sdf_point, ellipse_radii);
    }

    // Negative when inside the border
    float border_sdf = max(inner_sdf, outer_sdf);

    float4 color = background_color;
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
                    max(quad.border_widths.bottom, quad.border_widths.top),
                    max(quad.border_widths.right, quad.border_widths.left)
                );
                float border_width = is_horizontal ? dashed_border.x : dashed_border.y;
                dash_velocity = dv_numerator / border_width;
                t = is_horizontal ? the_point.x : the_point.y;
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
                            t = (the_point.x - r_tl) * dash_velocity;
                        } else {
                            dash_velocity = dv_b;
                            t = upto_bl - (the_point.x - r_bl) * dash_velocity;
                        }
                    } else {
                        if (center_to_point.x < 0.0) {
                            dash_velocity = dv_l;
                            t = upto_tl - (the_point.y - r_tl) * dash_velocity;
                        } else {
                            dash_velocity = dv_r;
                            t = upto_r + (the_point.y - r_tr) * dash_velocity;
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
                border_color.a *= dash_alpha(t, dash_period, dash_length, dash_velocity, antialias_threshold);
            } else if (unrounded) {
                // When there isn't enough space for the full gap between the
                // two start / end dashes of a straight border, reduce gap to
                // make them fit.
                float dash_gap = max_t - dash_length;
                if (dash_gap > 0.0) {
                    float dash_period = dash_length + dash_gap;
                    border_color.a *= dash_alpha(t, dash_period, dash_length, dash_velocity, antialias_threshold);
                }
            }
        }

        // Blend the border on top of the background and then linearly interpolate
        // between the two as we slide inside the background.
        float4 blended_border = over(background_color, border_color);
        color = lerp(background_color, blended_border,
                    saturate(antialias_threshold - inner_sdf));
    }

    return color * float4(1.0, 1.0, 1.0, saturate(antialias_threshold - outer_sdf));
}

/*
**
**              Shadows
**
*/

struct Shadow {
    uint order;
    float blur_radius;
    Bounds bounds;
    Corners corner_radii;
    Bounds content_mask;
    Hsla color;
    Bounds element_bounds;
    Corners element_corner_radii;
    uint inset;
    uint corner_shape;
};

struct ShadowVertexOutput {
    nointerpolation uint shadow_id: TEXCOORD0;
    float4 position: SV_Position;
    nointerpolation float4 color: COLOR;
    float4 clip_distance: SV_ClipDistance;
};

struct ShadowFragmentInput {
  nointerpolation uint shadow_id: TEXCOORD0;
  float4 position: SV_Position;
  nointerpolation float4 color: COLOR;
};

StructuredBuffer<Shadow> shadows: register(t1);

ShadowVertexOutput shadow_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint shadow_id = batch_start_index + instance_id;
    Shadow shadow = shadows[shadow_id];

    Bounds bounds;
    if (shadow.inset != 0u) {
        bounds = shadow.element_bounds;
    } else {
        // Leave room for the gaussian tail outside the shadow rect.
        float margin = 3.0 * shadow.blur_radius;
        bounds = shadow.bounds;
        bounds.origin -= margin;
        bounds.size += 2.0 * margin;
    }

    float4 device_position = to_device_position(unit_vertex, bounds);
    float4 clip_distance = distance_from_clip_rect(unit_vertex, bounds, shadow.content_mask);
    float4 color = hsla_to_rgba(shadow.color);

    ShadowVertexOutput output;
    output.position = device_position;
    output.color = color;
    output.shadow_id = shadow_id;
    output.clip_distance = clip_distance;

    return output;
}

float4 shadow_fragment(ShadowFragmentInput input): SV_TARGET {
    Shadow shadow = shadows[input.shadow_id];

    float2 half_size = shadow.bounds.size / 2.;
    float2 center = shadow.bounds.origin + half_size;
    float2 point0 = input.position.xy - center;
    float corner_radius = pick_corner_radius(point0, shadow.corner_radii);

    float alpha;
    if (shadow.blur_radius == 0.) {
        float distance = quad_sdf(input.position.xy, shadow.bounds, shadow.corner_radii, shadow.corner_shape);
        alpha = saturate(0.5 - distance);
    } else {
        // The signal is only non-zero in a limited range, so don't waste samples
        float low = point0.y - half_size.y;
        float high = point0.y + half_size.y;
        float start = clamp(-3. * shadow.blur_radius, low, high);
        float end = clamp(3. * shadow.blur_radius, low, high);

        // Accumulate samples (we can get away with surprisingly few samples)
        float step = (end - start) / 4.;
        float y = start + step * 0.5;
        alpha = 0.;
        for (int i = 0; i < 4; i++) {
            alpha += blur_along_x(point0.x, point0.y - y, shadow.blur_radius,
                                corner_radius, half_size, shadow.corner_shape) *
                    gaussian(y, shadow.blur_radius) * step;
            y += step;
        }
    }

    if (shadow.inset != 0u) {
        // The inset shadow is the complement of the (blurred) hole rect, clipped to the element.
        // `saturate(0.5 - d)` gives a 1-pixel antialiased edge: d <= -0.5 -> 1, d >= 0.5 -> 0.
        alpha = 1.0 - alpha;
        float element_distance = quad_sdf(input.position.xy, shadow.element_bounds,
                                          shadow.element_corner_radii, shadow.corner_shape);
        alpha *= saturate(0.5 - element_distance);
    }

    return input.color * float4(1., 1., 1., alpha);
}

/*
**
**              Path Rasterization
**
*/

struct PathRasterizationSprite {
    float2 xy_position;
    float2 st_position;
    Background color;
    Bounds bounds;
};

StructuredBuffer<PathRasterizationSprite> path_rasterization_sprites: register(t1);

struct PathVertexOutput {
    float4 position: SV_Position;
    float2 st_position: TEXCOORD0;
    nointerpolation uint vertex_id: TEXCOORD1;
    float4 clip_distance: SV_ClipDistance;
};

struct PathFragmentInput {
    float4 position: SV_Position;
    float2 st_position: TEXCOORD0;
    nointerpolation uint vertex_id: TEXCOORD1;
};

PathVertexOutput path_rasterization_vertex(uint vertex_id: SV_VertexID) {
    PathRasterizationSprite sprite = path_rasterization_sprites[vertex_id];

    PathVertexOutput output;
    output.position = to_device_position_impl(sprite.xy_position);
    output.st_position = sprite.st_position;
    output.vertex_id = vertex_id;
    output.clip_distance = distance_from_clip_rect_impl(sprite.xy_position, sprite.bounds);

    return output;
}

float4 path_rasterization_fragment(PathFragmentInput input): SV_Target {
    float2 dx = ddx(input.st_position);
    float2 dy = ddy(input.st_position);
    PathRasterizationSprite sprite = path_rasterization_sprites[input.vertex_id];

    Background background = sprite.color;
    Bounds bounds = sprite.bounds;

    float alpha;
    if (length(float2(dx.x, dy.x))) {
        alpha = 1.0;
    } else {
        float2 gradient = 2.0 * input.st_position.xx * float2(dx.x, dy.x) - float2(dx.y, dy.y);
        float f = input.st_position.x * input.st_position.x - input.st_position.y;
        float distance = f / length(gradient);
        alpha = saturate(0.5 - distance);
    }

    GradientColor gradient = prepare_gradient_color(
        background.tag, background.color_space, background.solid, background.colors);

    float4 color = gradient_color(background, input.position.xy, bounds,
        gradient.solid, gradient.color0, gradient.color1);
    return float4(color.rgb * color.a * alpha, alpha * color.a);
}

/*
**
**              Path Sprites
**
*/

struct PathSprite {
    Bounds bounds;
};

struct PathSpriteVertexOutput {
    float4 position: SV_Position;
    float2 texture_coords: TEXCOORD0;
};

StructuredBuffer<PathSprite> path_sprites: register(t1);

PathSpriteVertexOutput path_sprite_vertex(uint vertex_id: SV_VertexID, uint sprite_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    PathSprite sprite = path_sprites[sprite_id];

    // Don't apply content mask because it was already accounted for when rasterizing the path
    float4 device_position = to_device_position(unit_vertex, sprite.bounds);

    float2 screen_position = sprite.bounds.origin + unit_vertex * sprite.bounds.size;
    float2 texture_coords = screen_position / global_viewport_size;

    PathSpriteVertexOutput output;
    output.position = device_position;
    output.texture_coords = texture_coords;
    return output;
}

float4 path_sprite_fragment(PathSpriteVertexOutput input): SV_Target {
    return t_sprite.Sample(s_sprite, input.texture_coords);
}

/*
**
**              Underlines
**
*/

struct Underline {
    uint order;
    uint pad;
    Bounds bounds;
    Bounds content_mask;
    Hsla color;
    float thickness;
    uint wavy;
};

struct UnderlineVertexOutput {
  nointerpolation uint underline_id: TEXCOORD0;
  float4 position: SV_Position;
  nointerpolation float4 color: COLOR;
  float4 clip_distance: SV_ClipDistance;
};

struct UnderlineFragmentInput {
  nointerpolation uint underline_id: TEXCOORD0;
  float4 position: SV_Position;
  nointerpolation float4 color: COLOR;
};

StructuredBuffer<Underline> underlines: register(t1);

UnderlineVertexOutput underline_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint underline_id = batch_start_index + instance_id;
    Underline underline = underlines[underline_id];
    float4 device_position = to_device_position(unit_vertex, underline.bounds);
    float4 clip_distance = distance_from_clip_rect(unit_vertex, underline.bounds,
                                                    underline.content_mask);
    float4 color = hsla_to_rgba(underline.color);

    UnderlineVertexOutput output;
    output.position = device_position;
    output.color = color;
    output.underline_id = underline_id;
    output.clip_distance = clip_distance;
    return output;
}

float4 underline_fragment(UnderlineFragmentInput input): SV_Target {
    const float WAVE_FREQUENCY = 2.0;
    const float WAVE_HEIGHT_RATIO = 0.8;

    Underline underline = underlines[input.underline_id];
    if (underline.wavy) {
        float half_thickness = underline.thickness * 0.5;
        float2 origin = underline.bounds.origin;

        float2 st = ((input.position.xy - origin) / underline.bounds.size.y) - float2(0., 0.5);
        float frequency = (M_PI_F * WAVE_FREQUENCY * underline.thickness) / underline.bounds.size.y;
        float amplitude = (underline.thickness * WAVE_HEIGHT_RATIO) / underline.bounds.size.y;

        float sine = sin(st.x * frequency) * amplitude;
        float dSine = cos(st.x * frequency) * amplitude * frequency;
        float distance = (st.y - sine) / sqrt(1. + dSine * dSine);
        float distance_in_pixels = distance * underline.bounds.size.y;
        float distance_from_top_border = distance_in_pixels - half_thickness;
        float distance_from_bottom_border = distance_in_pixels + half_thickness;
        float alpha = saturate(
            0.5 - max(-distance_from_bottom_border, distance_from_top_border));
        return input.color * float4(1., 1., 1., alpha);
    } else {
        return input.color;
    }
}

/*
**
**              Monochrome sprites
**
*/

struct MonochromeSprite {
    uint order;
    uint pad;
    AtlasTile tile;
    Bounds bounds;
    Bounds content_mask;
    Hsla color;
    TransformationMatrix transformation;
};

struct MonochromeSpriteVertexOutput {
    float4 position: SV_Position;
    float2 tile_position: POSITION;
    nointerpolation float4 color: COLOR;
    float4 clip_distance: SV_ClipDistance;
};

struct MonochromeSpriteFragmentInput {
    float4 position: SV_Position;
    float2 tile_position: POSITION;
    nointerpolation float4 color: COLOR;
    float4 clip_distance: SV_ClipDistance;
};

StructuredBuffer<MonochromeSprite> mono_sprites: register(t1);

MonochromeSpriteVertexOutput monochrome_sprite_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint sprite_id = batch_start_index + instance_id;
    MonochromeSprite sprite = mono_sprites[sprite_id];
    float4 device_position =
        to_device_position_transformed(unit_vertex, sprite.bounds, sprite.transformation);
    float4 clip_distance = distance_from_clip_rect_transformed(unit_vertex, sprite.bounds, sprite.content_mask, sprite.transformation);
    float2 tile_position = to_tile_position(unit_vertex, sprite.tile);
    float4 color = hsla_to_rgba(sprite.color);

    MonochromeSpriteVertexOutput output;
    output.position = device_position;
    output.tile_position = tile_position;
    output.color = color;
    output.clip_distance = clip_distance;
    return output;
}

float4 monochrome_sprite_fragment(MonochromeSpriteFragmentInput input): SV_Target {
    float sample = t_sprite.Sample(s_sprite, input.tile_position).r;
    float alpha_corrected = apply_contrast_and_gamma_correction(sample, input.color.rgb, grayscale_enhanced_contrast, gamma_ratios);
    return float4(input.color.rgb, input.color.a * alpha_corrected);
}

MonochromeSpriteVertexOutput subpixel_sprite_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    return monochrome_sprite_vertex(vertex_id, instance_id);
}

SubpixelSpriteFragmentOutput subpixel_sprite_fragment(MonochromeSpriteFragmentInput input) {
    float3 sample = t_sprite.Sample(s_sprite, input.tile_position).rgb;
    if (is_bgr) {
        sample = sample.bgr;
    }
    float3 alpha_corrected = apply_contrast_and_gamma_correction3(sample, input.color.rgb, subpixel_enhanced_contrast, gamma_ratios);

    SubpixelSpriteFragmentOutput output;
    output.foreground = float4(input.color.rgb, 1.0f);
    output.alpha = float4(input.color.a * alpha_corrected, 1.0f);
    return output;
}

/*
**
**              Polychrome sprites
**
*/

struct PolychromeSprite {
    uint order;
    uint corner_shape;
    AtlasTile tile;
    uint grayscale;
    float opacity;
    Bounds bounds;
    Bounds content_mask;
    Corners corner_radii;
};

struct SurfaceParams {
    Bounds bounds;
    Bounds content_mask;
    float opacity;
    uint rotation;
    float2 sample_size;
};
StructuredBuffer<SurfaceParams> video_surfaces: register(t1);

struct SurfaceOutput {
    float4 position: SV_Position;
    float2 uv: TEXCOORD0;
    nointerpolation uint index: TEXCOORD1;
    float4 clip_distance: SV_ClipDistance;
};

SurfaceOutput surface_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    uint index = batch_start_index + instance_id;
    SurfaceParams surface = video_surfaces[index];
    float2 uv = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    SurfaceOutput output;
    output.position = to_device_position(uv, surface.bounds);
    output.clip_distance = distance_from_clip_rect(uv, surface.bounds, surface.content_mask);
    if (surface.rotation == 90) uv = float2(uv.y, 1.0 - uv.x);
    else if (surface.rotation == 180) uv = 1.0 - uv;
    else if (surface.rotation == 270) uv = float2(1.0 - uv.y, uv.x);
    output.uv = uv;
    output.index = index;
    return output;
}

float4 surface_fragment(SurfaceOutput input): SV_Target {
    SurfaceParams surface = video_surfaces[input.index];
    float2 grid = surface.sample_size;
    if (surface.rotation == 90 || surface.rotation == 270) grid = grid.yx;
    float2 position = input.uv * grid - 0.5;
    float2 base = (floor(position) + 0.5) / grid;
    float2 step = 1.0 / grid;
    float2 weight = frac(position);
    float3 top = lerp(t_sprite.Sample(s_sprite, base).rgb, t_sprite.Sample(s_sprite, base + float2(step.x, 0)).rgb, weight.x);
    float3 bottom = lerp(t_sprite.Sample(s_sprite, base + float2(0, step.y)).rgb, t_sprite.Sample(s_sprite, base + step).rgb, weight.x);
    return float4(lerp(top, bottom, weight.y), surface.opacity);
}

struct PolychromeSpriteVertexOutput {
    nointerpolation uint sprite_id: TEXCOORD0;
    float4 position: SV_Position;
    float2 tile_position: POSITION;
    float4 clip_distance: SV_ClipDistance;
};

struct PolychromeSpriteFragmentInput {
    nointerpolation uint sprite_id: TEXCOORD0;
    float4 position: SV_Position;
    float2 tile_position: POSITION;
};

StructuredBuffer<PolychromeSprite> poly_sprites: register(t1);

PolychromeSpriteVertexOutput polychrome_sprite_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint sprite_id = batch_start_index + instance_id;
    PolychromeSprite sprite = poly_sprites[sprite_id];
    float4 device_position = to_device_position(unit_vertex, sprite.bounds);
    float4 clip_distance = distance_from_clip_rect(unit_vertex, sprite.bounds,
                                                    sprite.content_mask);
    float2 tile_position = to_tile_position(unit_vertex, sprite.tile);

    PolychromeSpriteVertexOutput output;
    output.position = device_position;
    output.tile_position = tile_position;
    output.sprite_id = sprite_id;
    output.clip_distance = clip_distance;
    return output;
}

float4 polychrome_sprite_fragment(PolychromeSpriteFragmentInput input): SV_Target {
    PolychromeSprite sprite = poly_sprites[input.sprite_id];
    float4 sample = t_sprite.Sample(s_sprite, input.tile_position);
    float distance = quad_sdf(input.position.xy, sprite.bounds, sprite.corner_radii, sprite.corner_shape);

    float4 color = sample;
    if (sprite.grayscale != 0u) {
        float3 grayscale = dot(color.rgb, GRAYSCALE_FACTORS);
        color = float4(grayscale, sample.a);
    }
    color.a *= sprite.opacity * saturate(0.5 - distance);
    return color;
}

/*
**
**              Blur (backdrop-filter / filter)
**
** Shared by backdrop and content blur. The source texture is bound at t0 (t_sprite) and the
** parameters in the BlurParams constant buffer at b1. Three passes: downsample (full -> half
** res), separable gaussian (run twice), and a composite into a rounded rectangle.
*/

cbuffer BlurParams: register(b1) {
    Bounds blur_bounds;
    Bounds blur_content_mask;
    float4 blur_corner_radii;
    float2 blur_direction;
    float blur_sigma;
    float blur_opacity;
    float blur_tap_count;
    float blur_clip_rounded;
    // 1.0 = snapped 2:1 box downsample (anchor the half-res grid to a fixed 2px grid at the origin
    // so a stationary element blurs identically at every window size); 0.0 = 1:1 copy (scene blit).
    float blur_downsample;
    // Spacing between taps in pixels (gaussian passes only); >1 lets `blur_tap_count` taps span
    // very large radii without truncating the gaussian.
    float blur_tap_step;
    uint blur_corner_shape;
    uint3 blur_corner_shape_padding;
    float blur_bloom_intensity;
    float blur_crt_curvature;
    float blur_crt_scanlines;
    float blur_crt_collapse;
};

Texture2D t_blur_bloom : register(t1);

struct BlurVertexOutput {
    float4 position: SV_Position;
    float2 uv: TEXCOORD0;
};

BlurVertexOutput blur_fullscreen(uint vertex_id) {
    float2 uv = float2(float((vertex_id << 1u) & 2u), float(vertex_id & 2u));
    BlurVertexOutput output;
    output.uv = uv;
    output.position = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return output;
}

BlurVertexOutput blur_downsample_vertex(uint vertex_id: SV_VertexID) {
    return blur_fullscreen(vertex_id);
}

float4 blur_downsample_fragment(BlurVertexOutput input): SV_Target {
    if (blur_downsample > 0.5) {
        // Snapped 2:1 box downsample. Half-res texel `px` samples source at full-res coordinate
        // 2*px + 1 (the boundary between source texels 2*px and 2*px+1), so one bilinear tap
        // averages exactly that pair. Anchored to the origin and independent of the viewport size,
        // so an element at fixed pixels blurs identically at every window size — otherwise the
        // implicit floor(W/2) grid stretches and the halo wobbles by ~1px on resize.
        uint sw, sh;
        t_sprite.GetDimensions(sw, sh);
        float2 src_uv = (floor(input.position.xy) * 2.0 + 1.0) / float2(sw, sh);
        float4 sample = t_sprite.SampleLevel(s_sprite, src_uv, 0.0);
        if (blur_bloom_intensity > 0.001) {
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
    // 1:1 copy at matching resolution (used to blit the offscreen scene into the swapchain).
    return t_sprite.SampleLevel(s_sprite, input.uv, 0.0);
}

BlurVertexOutput blur_vertex(uint vertex_id: SV_VertexID) {
    return blur_fullscreen(vertex_id);
}

float4 blur_fragment(BlurVertexOutput input): SV_Target {
    int taps = int(blur_tap_count);
    float4 color = float4(0.0, 0.0, 0.0, 0.0);
    float weight_sum = 0.0;
    [loop]
    for (int i = -taps; i <= taps; i++) {
        float offset = float(i) * blur_tap_step;
        float weight = gaussian(offset, blur_sigma);
        color += t_sprite.SampleLevel(s_sprite, input.uv + blur_direction * offset, 0.0) * weight;
        weight_sum += weight;
    }
    return color / max(weight_sum, 1e-5);
}

struct BlurCompositeVertexOutput {
    float4 position: SV_Position;
    float4 clip_distance: SV_ClipDistance;
};

struct BlurCompositeFragmentInput {
    float4 position: SV_Position;
};

BlurCompositeVertexOutput blur_composite_vertex(uint vertex_id: SV_VertexID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    BlurCompositeVertexOutput output;
    output.position = to_device_position(unit_vertex, blur_bounds);
    output.clip_distance = distance_from_clip_rect(unit_vertex, blur_bounds, blur_content_mask);
    return output;
}

float4 blur_composite_fragment(BlurCompositeFragmentInput input): SV_Target {
    Corners radii;
    radii.top_left = blur_corner_radii.x;
    radii.top_right = blur_corner_radii.y;
    radii.bottom_right = blur_corner_radii.z;
    radii.bottom_left = blur_corner_radii.w;
    float distance = quad_sdf(input.position.xy, blur_bounds, radii, blur_corner_shape);
    // Backdrop clips to the rounded rect (the panel has a defined shape); content blur bleeds past
    // its bounds like CSS `filter: blur`, so its shape comes from the blurred group's own alpha.
    float coverage = blur_clip_rounded > 0.5 ? saturate(0.5 - distance) : 1.0;

    if (blur_bloom_intensity > 0.001 || blur_crt_curvature > 0.001 ||
        blur_crt_scanlines > 0.001 || blur_crt_collapse > 0.001) {
        uint fw, fh, bw, bh;
        t_sprite.GetDimensions(fw, fh);
        t_blur_bloom.GetDimensions(bw, bh);
        float2 rect_size = max(blur_bounds.size, float2(1.0, 1.0));
        float2 rect_origin = float2(blur_bounds.origin.x, blur_bounds.origin.y);
        float2 local_uv = (input.position.xy - rect_origin) / rect_size;
        float2 full_size = float2(fw, fh);
        float2 bloom_half_size = float2(bw, bh);

        float collapse_mask = 1.0;
        float collapse_flash = 0.0;
        if (blur_crt_collapse > 0.001) {
            float t = saturate(blur_crt_collapse);
            float t1 = saturate(t / 0.52);
            float t2 = saturate((t - 0.52) / 0.34);
            float t3 = saturate((t - 0.86) / 0.14);
            float ease1 = t1 * t1 * (3.0 - 2.0 * t1);
            float ease2 = t2 * t2;
            float scale_y = lerp(1.0, 0.008, ease1);
            float scale_x = lerp(1.0, 0.008, ease2);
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

        float2 centered = local_uv * 2.0 - 1.0;
        float bezel_mask = 1.0;
        if (blur_crt_curvature > 0.001) {
            float r2 = dot(centered, centered);
            float2 warped = centered * (1.0 + blur_crt_curvature * r2);
            local_uv = warped * 0.5 + 0.5;
            float2 oob = max(abs(warped) - 1.0, float2(0.0, 0.0));
            bezel_mask = 1.0 - smoothstep(0.0, 0.012, length(oob));
            centered = warped;
        }

        float2 sample_px = rect_origin + clamp(local_uv, 0.0, 1.0) * rect_size;
        float2 sharp_uv = clamp(sample_px / full_size, float2(0.0005, 0.0005), float2(0.9995, 0.9995));
        float4 sharp = t_sprite.SampleLevel(s_sprite, sharp_uv, 0.0);
        if (blur_crt_scanlines > 0.001) {
            float edge_factor = 0.25 + 0.75 * saturate(length(centered));
            float shift_x = (0.55 * blur_crt_scanlines * edge_factor) / full_size.x;
            float r = t_sprite.SampleLevel(s_sprite, clamp(sharp_uv + float2(shift_x, 0.0), float2(0.0005, 0.0005), float2(0.9995, 0.9995)), 0.0).r;
            float b = t_sprite.SampleLevel(s_sprite, clamp(sharp_uv - float2(shift_x, 0.0), float2(0.0005, 0.0005), float2(0.9995, 0.9995)), 0.0).b;
            sharp = float4(r, sharp.g, b, sharp.a);
        }

        float3 rgb = sharp.rgb;
        if (blur_bloom_intensity > 0.001) {
            float2 bloom_uv = clamp(sample_px / (2.0 * bloom_half_size), float2(0.001, 0.001), float2(0.999, 0.999));
            float3 glow = t_blur_bloom.SampleLevel(s_sprite, bloom_uv, 0.0).rgb;
            float3 halation = glow * float3(1.05, 1.0, 0.97);
            rgb = saturate(rgb + halation * blur_bloom_intensity * (1.0 - rgb * 0.42));
        }

        if (blur_crt_scanlines > 0.001) {
            float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
            float scan = 0.5 - 0.5 * sin(sample_px.y * 1.5707963);
            float scan_depth = blur_crt_scanlines * 0.14 * (1.0 - saturate(luma) * 0.55);
            float vignette = 1.0 - blur_crt_scanlines * 0.18 * pow(saturate(length(centered) * 0.72), 2.2);
            rgb *= (1.0 - scan_depth * scan) * vignette;
        }

        rgb = saturate(rgb * bezel_mask * collapse_mask + float3(0.92, 0.97, 1.0) * collapse_flash);
        float out_alpha = max(sharp.a, saturate(collapse_flash));
        float a = coverage * blur_opacity;
        return float4(rgb * a, out_alpha * a);
    }

    // Sample the half-res blur by screen position, on the SAME fixed 2:1 grid the snapped downsample
    // wrote (anchored at the origin, independent of viewport parity): 2 * the half-res texture size
    // maps screen pixel p to half-res texel p/2 at every window size, so it doesn't wobble on resize.
    uint hw, hh;
    t_sprite.GetDimensions(hw, hh);
    // Clip-only groups retain full resolution; blurred groups use the fixed 2:1 grid.
    float source_scale = blur_downsample > 0.5 ? 2.0 : 1.0;
    float2 uv = input.position.xy / (source_scale * float2(hw, hh));
    float4 blurred = t_sprite.SampleLevel(s_sprite, uv, 0.0);
    // The blurred sample is premultiplied (blurring against the transparent surround scales rgb
    // with the fading alpha), so output premultiplied and use a premultiplied-blend state. A
    // backdrop's scene is opaque (so this replaces); a content-filter group is transparent outside
    // its subtree (so the target shows through there instead of darkening).
    float a = coverage * blur_opacity;
    return float4(blurred.rgb * a, blurred.a * a);
}
