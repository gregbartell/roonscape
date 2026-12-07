#version 330 core
out vec4 color;
uniform vec2 fboSize;
uniform float aspect;

const int poolCount = 6;
uniform vec4 poolMotion[poolCount];
uniform vec4 poolColorRadius[poolCount];
uniform vec3 palette[3];
uniform vec4 flowBroad, flowDetail;
uniform vec2 railBounds;
uniform float railLuminance, live;
uniform bool lightPalette, darkPaletteOnly;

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

vec2 flowWarp(vec2 stage) {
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

vec3 paletteGradient(vec2 stage) {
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

vec3 anchorRailLuminance(vec3 linear, float rail) {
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

void main() {
    // Evaluate canonical ArtworkLeft top-down UVs directly in texture space so
    // native compositing samples (vec2(pixel) + 0.5) / physicalViewport with
    // exact horizontal mirroring across even and odd viewports.
    vec2 uv = gl_FragCoord.xy / fboSize;
    vec2 stage = vec2(uv.x*aspect, uv.y);
    float rail = smoothstep(railBounds.x, railBounds.y, uv.x);
    vec2 warped = stage + flowWarp(stage)*mix(1.0, 0.5, rail);
    vec3 base = paletteGradient(warped);

    const float baseWeight = 0.22;
    vec3 pigment = base*baseWeight;
    float density = 0.0;
    float overlap = 0.0;
    for (int i = 0; i < poolCount; ++i) {
        vec4 motion = poolMotion[i];
        vec4 pool = poolColorRadius[i];
        vec2 offset = warped - motion.xy;
        float along = dot(offset, motion.zw);
        float across = dot(offset, vec2(-motion.w, motion.z));
        float weight = exp(-(0.45*along*along + across*across)/(pool.w*pool.w));
        pigment += pool.xyz*weight;
        overlap += density*weight;
        density += weight;
    }
    pigment /= baseWeight + density;

    float glow = overlap/(overlap + 0.6) * live * mix(1.0, 0.35, rail);
    float deviation = 0.75*(pigment.x - base.x) + (lightPalette ? 0.03 : 0.055)*glow;
    float limit = mix(0.13, 0.035, rail) * (lightPalette ? 0.8 : 1.0);
    float lightness = base.x + deviation*inversesqrt(1.0 + (deviation*deviation)/(limit*limit));
    if (darkPaletteOnly) {
        const float ceiling = 0.33;
        const float knee = 0.04;
        float below = clamp(0.5 + 0.5*(ceiling - lightness)/knee, 0.0, 1.0);
        lightness = mix(ceiling, lightness, below) - knee*below*(1.0 - below);
    }
    vec2 chroma = mix(pigment.yz, base.yz, 0.50*rail);
    float chromaLimit = max(0.035 + 0.2*lightness, length(base.yz)*1.1);
    chroma *= min(1.0, chromaLimit/max(length(chroma), 0.00001));
    vec3 linear = clamp(oklabToLinear(vec3(lightness, chroma)), 0.0, 1.0);
    linear = anchorRailLuminance(linear, rail);
    if (darkPaletteOnly) {
        float luminance = dot(linear, vec3(0.2126, 0.7152, 0.0722));
        linear *= 0.04/max(0.04, luminance);
    }
    color = vec4(clamp(linearToSrgb(linear), 0.0, 1.0), 1.0);
}
