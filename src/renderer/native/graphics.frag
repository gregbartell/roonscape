#version 330 core
in vec2 position;
out vec4 color;
uniform vec2 viewport, physicalViewport;
uniform isampler2D noise;
uniform sampler2D art0, art1, art2;
uniform isampler2D gradient0, gradient1, gradient2;
struct Graphic {
    vec4 bounds, plateBounds;
    vec4 background, border, plate, quiet, muted;
    uvec3 steps;
    float borderWidth, shadowRadius, shadowY, shadowAlpha, weight, artworkOpacity;
    bool hasArtwork, hasGradient;
#ifdef PIGMENT_CURRENTS
    bool hasPigmentCurrents;
#endif
};
uniform Graphic graphics[3];

#ifdef PIGMENT_CURRENTS
const int poolCount = 6;
struct PigmentCurrents {
    vec4 poolMotion[poolCount];
    vec4 poolColorRadius[poolCount];
    vec3 palette[3];
    vec4 flowBroad, flowDetail;
    vec2 railBounds;
    float railLuminance, live;
    bool mirrored, lightPalette, darkPaletteOnly;
};
uniform PigmentCurrents pigmentCurrents[3];

uvec3 pigmentHash(uvec3 bits) {
    bits = (bits ^ (bits >> 16u)) * 0x7feb352du;
    bits = (bits ^ (bits >> 15u)) * 0x846ca68bu;
    return bits ^ (bits >> 16u);
}

float simplex(vec2 p) {
    const float skew = 0.3660254038;
    const float unskew = 0.2113248654;
    vec2 cell = floor(p + (p.x + p.y)*skew);
    vec2 first = p - cell + (cell.x + cell.y)*unskew;
    vec2 corner = first.x > first.y ? vec2(1, 0) : vec2(0, 1);
    vec2 second = first - corner + unskew;
    vec2 third = first - 1.0 + 2.0*unskew;

    uvec3 x = uvec3(ivec3(cell.x + vec3(0, corner.x, 1)));
    uvec3 y = uvec3(ivec3(cell.y + vec3(0, corner.y, 1)));
    uvec3 hash = pigmentHash(x ^ (y * 0x9e3779b9u));
    vec3 signX = vec3(hash & 1u)*2.0 - 1.0;
    vec3 signY = vec3((hash >> 1u) & 1u)*2.0 - 1.0;
    vec3 dx = vec3(first.x, second.x, third.x);
    vec3 dy = vec3(first.y, second.y, third.y);
    vec3 axis = signX * mix(dx, dy, vec3((hash >> 1u) & 1u));
    vec3 diagonal = (signX*dx + signY*dy)*0.7071067812;
    vec3 gradient = mix(axis, diagonal, vec3((hash >> 2u) & 1u));
    vec3 falloff = max(0.5 - dx*dx - dy*dy, 0.0);
    falloff *= falloff;
    return 70.0*dot(falloff*falloff, gradient);
}

vec2 flowWarp(vec2 stage, vec4 flowBroad, vec4 flowDetail) {
    vec2 broad = stage*1.2;
    vec2 detail = stage*2.6;
    return 0.085*vec2(simplex(broad + flowBroad.xy),
                      simplex(broad + flowBroad.zw))
         + 0.035*vec2(simplex(detail + flowDetail.xy),
                      simplex(detail + flowDetail.zw));
}

vec3 linearToOklab(vec3 linear) {
    vec3 lms = pow(max(mat3(
        0.4122214708, 0.2119034982, 0.0883024619,
        0.5363325363, 0.6806995451, 0.2817188376,
        0.0514459929, 0.1073969566, 0.6299787005
    ) * linear, vec3(0.0)), vec3(1.0 / 3.0));
    return mat3(
        0.2104542553,  1.9779984951,  0.0259040371,
        0.7936177850, -2.4285922050,  0.7827717662,
       -0.0040720468,  0.4505937099, -0.8086757660
    ) * lms;
}

vec3 paletteGradient(vec3 palette[3], vec2 stage, float aspect) {
    const float angle = radians(112.0);
    const vec2 direction = vec2(sin(angle), -cos(angle));
    float along = dot(stage, direction) / dot(vec2(aspect, 1), direction);
    const float artworkHold = 0.21;
    const float backgroundStop = 0.57;
    vec3 linear;
    if (along <= artworkHold) {
        linear = palette[0];
    } else if (along < backgroundStop) {
        float t = (along - artworkHold) / (backgroundStop - artworkHold);
        linear = mix(palette[0], palette[1], t);
    } else if (along < 1.0) {
        float t = (along - backgroundStop) / (1.0 - backgroundStop);
        linear = mix(palette[1], palette[2], t);
    } else {
        linear = palette[2];
    }
    return linearToOklab(linear);
}

vec3 oklabToLinear(vec3 lab) {
    vec3 lms = mat3(
        1.0,           1.0,           1.0,
        0.3963377774, -0.1055613458, -0.0894841775,
        0.2158037573, -0.0638541728, -1.2914855480
    ) * lab;
    return mat3(
         4.0767416621, -1.2684380046, -0.0041960863,
        -3.3077115913,  2.6097574011, -0.7034186147,
         0.2309699292, -0.3413193965,  1.7076147010
    ) * (lms*lms*lms);
}

vec3 linearToSrgb(vec3 linear) {
    return mix(linear*12.92, 1.055*pow(linear, vec3(1.0/2.4)) - 0.055,
               step(vec3(0.0031308), linear));
}

vec3 anchorRailLuminance(vec3 linear, float rail, float railLuminance, bool lightPalette) {
    float luminance = dot(linear, vec3(0.2126, 0.7152, 0.0722));
    if (lightPalette) {
        const float ditherHeadroom = 0.010;
        float minimum = min(1.0, railLuminance + ditherHeadroom);
        float lift = max(minimum - luminance, 0.0)/max(1.0 - luminance, 0.00001);
        return mix(linear, vec3(1), lift*rail);
    }
    const float ditherHeadroom = 0.003;
    float maximum = max(0.0, railLuminance - ditherHeadroom);
    float attenuation = min(1.0, maximum/max(luminance, 0.00001));
    return linear * mix(1.0, attenuation, rail);
}

float triangularDither(ivec2 pixel) {
    uint bits = pigmentHash(uvec3(uint(pixel.x) ^ (uint(pixel.y)*0x9e3779b9u))).x;
    vec2 noisePair = vec2(bits & 65535u, bits >> 16u) / 65535.0;
    return (noisePair.x + noisePair.y - 1.0) / 255.0;
}

vec3 pigmentColor(PigmentCurrents frame) {
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    pixel.y = int(physicalViewport.y) - 1 - pixel.y;
    if (frame.mirrored) pixel.x = int(physicalViewport.x) - 1 - pixel.x;
    vec2 uv = (vec2(pixel) + 0.5) / physicalViewport;
    float aspect = viewport.x/viewport.y;
    vec2 stage = vec2(uv.x*aspect, uv.y);
    float rail = smoothstep(frame.railBounds.x, frame.railBounds.y, uv.x);
    vec2 warped = stage + flowWarp(stage, frame.flowBroad, frame.flowDetail)*mix(1.0, 0.5, rail);
    vec3 base = paletteGradient(frame.palette, warped, aspect);

    const float baseWeight = 0.22;
    vec3 pigment = base*baseWeight;
    float density = 0.0;
    float overlap = 0.0;
    for (int i = 0; i < poolCount; ++i) {
        vec4 motion = frame.poolMotion[i];
        vec4 pool = frame.poolColorRadius[i];
        vec2 offset = warped - motion.xy;
        float along = dot(offset, motion.zw);
        float across = dot(offset, vec2(-motion.w, motion.z));
        float weight = exp(-(0.45*along*along + across*across)/(pool.w*pool.w));
        pigment += pool.xyz*weight;
        overlap += density*weight;
        density += weight;
    }
    pigment /= baseWeight + density;

    float glow = overlap/(overlap + 0.6) * frame.live * mix(1.0, 0.35, rail);
    float deviation = 0.75*(pigment.x - base.x) + (frame.lightPalette ? 0.03 : 0.055)*glow;
    float limit = mix(0.13, 0.035, rail) * (frame.lightPalette ? 0.8 : 1.0);
    float lightness = base.x + deviation*inversesqrt(1.0 + (deviation*deviation)/(limit*limit));
    if (frame.darkPaletteOnly) {
        const float ceiling = 0.33;
        const float knee = 0.04;
        float below = clamp(0.5 + 0.5*(ceiling - lightness)/knee, 0.0, 1.0);
        lightness = mix(ceiling, lightness, below) - knee*below*(1.0 - below);
    }
    vec2 chroma = mix(pigment.yz, base.yz, 0.50*rail);
    float chromaLimit = max(0.035 + 0.2*lightness, length(base.yz)*1.1);
    chroma *= min(1.0, chromaLimit/max(length(chroma), 0.00001));
    vec3 linear = clamp(oklabToLinear(vec3(lightness, chroma)), 0.0, 1.0);
    linear = anchorRailLuminance(linear, rail, frame.railLuminance, frame.lightPalette);
    if (frame.darkPaletteOnly) {
        float luminance = dot(linear, vec3(0.2126, 0.7152, 0.0722));
        linear *= 0.04/max(0.04, luminance);
    }
    return clamp(linearToSrgb(linear) + triangularDither(pixel), 0.0, 1.0);
}
#endif

float coverage(vec2 p, vec4 r) {
    vec2 edge = min(p-r.xy, r.xy+r.zw-p);
    vec2 amount = clamp(edge + vec2(0.5), 0.0, 1.0);
    return amount.x * amount.y;
}
vec3 erfApprox(vec3 x) {
    vec3 s = sign(x), a = abs(x);
    vec3 t = 1.0 / (1.0 + 0.3275911 * a);
    return s * (1.0 - (((((1.061405429*t - 1.453152027)*t)
        + 1.421413741)*t - 0.284496736)*t + 0.254829592)*t*exp(-a*a));
}
float shadow(vec2 p, vec4 r, float radius) {
    float sigma = max(radius * 0.5, 0.01);
    // Beyond six standard deviations the erf approximation rounds to one
    // in float precision, so this product is exactly zero.
    if (any(lessThan(p, r.xy-vec2(6.0*sigma)))
        || any(greaterThan(p, r.xy+r.zw+vec2(6.0*sigma)))) return 0.0;
    vec2 low = (p-r.xy) / (sigma * 1.41421356237);
    vec2 high = (p-r.xy-r.zw) / (sigma * 1.41421356237);
    vec2 c = (erfApprox(vec3(low, 0)).xy - erfApprox(vec3(high, 0)).xy) * 0.5;
    return c.x*c.y;
}
vec3 gradientColor(Graphic g, isampler2D lookup) {
    uvec2 pixel = uvec2(position * physicalViewport);
    uint index = (g.steps.x + pixel.x*g.steps.y + pixel.y*g.steps.z) >> 16;
    ivec4 entry = texelFetch(lookup, ivec2(index & 255u, index >> 8), 0);
    ivec3 value = entry.rgb;
    if (entry.a != 0) value += texelFetch(noise, ivec2(pixel & uvec2(127u)), 0).rgb;
    // Negative rounded channels clamp to zero, so clamp before rounding and
    // shift nonnegative values instead of dividing signed values per channel.
    ivec3 rounded = (max(value, ivec3(0)) + 8192) >> 14;
    return vec3(min(rounded, ivec3(255))) / 255.0;
}
vec3 drawGraphic(int slot, sampler2D artwork, isampler2D lookup) {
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
    vec2 p = position * viewport;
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
    if (g.hasPigmentCurrents) background = pigmentColor(pigmentCurrents[slot]);
    else
#endif
    background = g.hasGradient ? gradientColor(g, lookup) : g.background.rgb;
    if (g.bounds.z <= 0.0 || g.bounds.w <= 0.0 || g.artworkOpacity <= 0.0) return background;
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
    if (graphics[0].weight > 0.0) result += drawGraphic(0,art0,gradient0)*graphics[0].weight;
    if (graphics[1].weight > 0.0) result += drawGraphic(1,art1,gradient1)*graphics[1].weight;
    if (graphics[2].weight > 0.0) result += drawGraphic(2,art2,gradient2)*graphics[2].weight;
    color = vec4(result,1);
}
