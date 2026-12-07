#version 330 core
#ifndef GRAPHIC_COUNT
#define GRAPHIC_COUNT 3
#endif
out vec4 color;
uniform vec2 viewport, physicalViewport;
uniform isampler2D noise;
uniform sampler2D art0;
uniform isampler2D gradient0;
#ifdef PIGMENT_CURRENTS
uniform sampler2D pigment0;
#endif
#if GRAPHIC_COUNT > 1
uniform sampler2D art1;
uniform isampler2D gradient1;
#ifdef PIGMENT_CURRENTS
uniform sampler2D pigment1;
#endif
#endif
#if GRAPHIC_COUNT > 2
uniform sampler2D art2;
uniform isampler2D gradient2;
#ifdef PIGMENT_CURRENTS
uniform sampler2D pigment2;
#endif
#endif
struct Graphic {
    vec4 bounds, plateBounds;
    vec4 background, border, plate, quiet, muted;
    uvec3 steps;
    float borderWidth, shadowRadius, shadowY, shadowAlpha, weight, artworkOpacity;
    bool hasArtwork, hasGradient;
#ifdef PIGMENT_CURRENTS
    bool hasPigmentCurrents, pigmentMirrored;
#endif
};
uniform Graphic graphics[GRAPHIC_COUNT];

ivec2 fragPixel() {
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    pixel.y = int(physicalViewport.y) - 1 - pixel.y;
    return pixel;
}

#ifdef PIGMENT_CURRENTS
vec3 ignDither(ivec2 pixel) {
    vec2 p = vec2(uvec2(pixel) & uvec2(127u));
    float d1 = fract(dot(p, vec2(0.06711056, 0.00583715)));
    float d2 = fract(dot(p, vec2(0.00583715, 0.06711056)) + 0.4173291);
    const vec3 m = vec3(52.9829189, 39.20495, 93.06832);
    return (fract(d1 * m) - fract(d2 * m)) * (1.0 / 255.0);
}

vec3 pigmentSample(sampler2D pigmentTex, bool mirrored) {
    ivec2 pixel = fragPixel();
    if (mirrored) pixel.x = int(physicalViewport.x) - 1 - pixel.x;
    vec2 uv = (vec2(pixel) + 0.5) / physicalViewport;
    return clamp(texture(pigmentTex, uv).rgb + ignDither(pixel), 0.0, 1.0);
}
#endif

float coverage(vec2 p, vec4 r) {
    vec2 edge = min(p-r.xy, r.xy+r.zw-p);
    vec2 amount = clamp(edge + vec2(0.5), 0.0, 1.0);
    return amount.x * amount.y;
}
vec2 erfApprox(vec2 x) {
    vec2 s = sign(x), a = abs(x);
    vec2 t = 1.0 / (1.0 + 0.3275911 * a);
    return s * (1.0 - (((((1.061405429*t - 1.453152027)*t)
        + 1.421413741)*t - 0.284496736)*t + 0.254829592)*t*exp(-a*a));
}
float shadow(vec2 p, vec4 r, float radius) {
    float sigma = max(radius * 0.5, 0.01);
    // Beyond six standard deviations the erf approximation rounds to one
    // in float precision, so this product is exactly zero.
    if (any(lessThan(p, r.xy-vec2(6.0*sigma)))
        || any(greaterThan(p, r.xy+r.zw+vec2(6.0*sigma)))) return 0.0;
    float invSigmaSqrt2 = 1.0 / (sigma * 1.41421356237);
    vec2 low = (p-r.xy) * invSigmaSqrt2;
    vec2 high = (p-r.xy-r.zw) * invSigmaSqrt2;
    vec2 c = (erfApprox(low) - erfApprox(high)) * 0.5;
    return c.x*c.y;
}
vec3 gradientColor(Graphic g, isampler2D lookup) {
    uvec2 pixel = uvec2(fragPixel());
    uint index = (g.steps.x + pixel.x*g.steps.y + pixel.y*g.steps.z) >> 16;
    if (index <= 13762u && g.quiet.a == 1.0) return g.quiet.rgb;
    ivec4 entry = texelFetch(lookup, ivec2(index & 255u, index >> 8), 0);
    ivec3 value = entry.rgb;
    if (entry.a != 0) value += texelFetch(noise, ivec2(pixel & uvec2(127u)), 0).rgb;
    // Negative rounded channels clamp to zero, so clamp before rounding and
    // shift nonnegative values instead of dividing signed values per channel.
    ivec3 rounded = (max(value, ivec3(0)) + 8192) >> 14;
    return vec3(min(rounded, ivec3(255))) / 255.0;
}
#ifdef PIGMENT_CURRENTS
vec3 drawGraphic(int slot, sampler2D artwork, isampler2D lookup, sampler2D pigmentTex) {
#else
vec3 drawGraphic(int slot, sampler2D artwork, isampler2D lookup) {
#endif
    Graphic g = graphics[slot];
#ifdef SHARED_GEOMETRY
    g.bounds = graphics[0].bounds;
    g.plateBounds = graphics[0].plateBounds;
    g.borderWidth = graphics[0].borderWidth;
    g.shadowRadius = graphics[0].shadowRadius;
    g.shadowY = graphics[0].shadowY;
    g.hasArtwork = true;
    g.artworkOpacity = 1.0;
#endif
    vec2 p = (vec2(fragPixel()) + 0.5) * (viewport / physicalViewport);
    vec4 inside = g.bounds + vec4(g.borderWidth, g.borderWidth, -2*g.borderWidth, -2*g.borderWidth);
    float inner = coverage(p, inside);
    vec4 texel = vec4(0);
    if (g.hasArtwork && g.artworkOpacity > 0.0 && inner > 0.0) {
        texel = texture(artwork, (p-inside.xy)/inside.zw);
        // Opaque artwork completely covers the backdrop and decorations.
        if (g.artworkOpacity == 1.0 && inner == 1.0 && texel.a == 1.0) return texel.rgb;
    }
    vec3 background;
#ifdef PIGMENT_CURRENTS
    if (g.hasPigmentCurrents) background = pigmentSample(pigmentTex, g.pigmentMirrored);
    else
#endif
    background = g.hasGradient ? gradientColor(g, lookup) : g.background.rgb;
    if (g.bounds.z <= 0.0 || g.bounds.w <= 0.0 || g.artworkOpacity <= 0.0) return background;
    if (g.hasArtwork && inner == 1.0 && texel.a == 1.0 && g.borderWidth >= 0.0)
        return mix(background, texel.rgb, g.artworkOpacity);
    vec3 result = background;
    vec4 shadowBounds = g.bounds + vec4(0, g.shadowY, 0, 0);
    result = mix(result, g.background.rgb, shadow(p, shadowBounds, g.shadowRadius)*g.shadowAlpha);
    result = mix(result, g.plate.rgb, coverage(p, g.plateBounds)*g.plate.a);
    float outer = coverage(p, g.bounds);
    vec3 field = g.quiet.rgb;
    if (!g.hasArtwork) {
        // The quiet artwork field retains its authored 142-degree three-stop
        // treatment and inset border independently of the supplied-art path.
        vec2 q = (p-g.bounds.xy)/g.bounds.zw;
        vec2 direction = vec2(0.6156614753, 0.7880107536);
        float t = dot(q, direction) / (direction.x+direction.y);
        vec3 first = mix(g.quiet.rgb, g.muted.rgb, 0.09);
        field = t < 0.52 ? mix(first, g.quiet.rgb, clamp(t/0.52,0.0,1.0))
                         : mix(g.quiet.rgb, g.background.rgb, clamp((t-0.52)/0.48,0.0,1.0));
        float inner = coverage(p, g.bounds+vec4(24,24,-48,-48));
        field = mix(field, g.background.rgb, (1.0-inner)*0.16);
    }
    result = mix(result, field, outer);
    result = mix(result, g.border.rgb, max(0.0,outer-inner)*g.border.a);
    if (g.hasArtwork) {
        result = mix(result, texel.rgb, inner*texel.a);
    }
    return mix(background, result, g.artworkOpacity);
}
void main() {
    vec3 result = vec3(0);
#ifdef PIGMENT_CURRENTS
    if (graphics[0].weight > 0.0) result += drawGraphic(0,art0,gradient0,pigment0)*graphics[0].weight;
#if GRAPHIC_COUNT > 1
    if (graphics[1].weight > 0.0) result += drawGraphic(1,art1,gradient1,pigment1)*graphics[1].weight;
#endif
#if GRAPHIC_COUNT > 2
    if (graphics[2].weight > 0.0) result += drawGraphic(2,art2,gradient2,pigment2)*graphics[2].weight;
#endif
#else
    if (graphics[0].weight > 0.0) result += drawGraphic(0,art0,gradient0)*graphics[0].weight;
#if GRAPHIC_COUNT > 1
    if (graphics[1].weight > 0.0) result += drawGraphic(1,art1,gradient1)*graphics[1].weight;
#endif
#if GRAPHIC_COUNT > 2
    if (graphics[2].weight > 0.0) result += drawGraphic(2,art2,gradient2)*graphics[2].weight;
#endif
#endif
    color = vec4(result,1);
}
