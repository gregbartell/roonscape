#version 330 core
out vec4 color;
uniform vec2 fboSize;
uniform float aspect;

const int poolCount = 6;
uniform vec4 poolMotion[poolCount];
uniform vec4 poolColorRadius[poolCount];
uniform sampler2D paletteLut;
uniform vec4 flowBroad, flowDetail;
uniform vec2 railBounds;
uniform float contrastLuminance, live;
uniform bool lightPalette, darkPaletteOnly;

const vec3 luminanceWeights = vec3(0.2126, 0.7152, 0.0722);

vec3 mod289(vec3 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
vec2 mod289(vec2 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
vec3 permute(vec3 x) { return mod289(((x * 34.0) + 1.0) * x); }

float simplex(vec2 v) {
    const vec4 C = vec4(0.211324865405187,
                        0.366025403784439,
                       -0.577350269189626,
                        0.024390243902439);
    vec2 i = floor(v + dot(v, C.yy));
    vec2 x0 = v - i + dot(i, C.xx);
    vec2 i1 = x0.x > x0.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
    vec4 x12 = x0.xyxy + C.xxzz;
    x12.xy -= i1;
    i = mod289(i);
    vec3 p = permute(permute(i.y + vec3(0.0, i1.y, 1.0)) + i.x + vec3(0.0, i1.x, 1.0));
    vec3 m = max(0.5 - vec3(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)), 0.0);
    m = m * m;
    m = m * m;
    vec3 x = 2.0 * fract(p * C.www) - 1.0;
    vec3 h = abs(x) - 0.5;
    vec3 ox = floor(x + 0.5);
    vec3 a0 = x - ox;
    m *= 1.79284291400159 - 0.85373472095314 * (a0 * a0 + h * h);
    vec3 g;
    g.x = a0.x * x0.x + h.x * x0.y;
    g.yz = a0.yz * x12.xz + h.yz * x12.yw;
    // Scale 105.0 matches the prior unit-gradient simplex RMS amplitude (~0.379).
    return 105.0 * dot(m, g);
}

vec2 flowWarp(vec2 stage) {
    vec2 broad = stage*1.2;
    vec2 detail = stage*2.6;
    return 0.085*vec2(simplex(broad + flowBroad.xy),
                      simplex(broad + flowBroad.zw))
         + 0.035*vec2(simplex(detail + flowDetail.xy),
                      simplex(detail + flowDetail.zw));
}

vec4 paletteGradient(vec2 stage) {
    const float angle = radians(112.0);
    const vec2 direction = vec2(sin(angle), -cos(angle));
    float along = dot(stage, direction) / dot(vec2(aspect, 1.0), direction);
    float t = clamp((along - 0.21) * (1.0 / 0.79), 0.0, 1.0);
    float lutU = (t * 553.0 + 0.5) * (1.0 / 554.0);
    return texture(paletteLut, vec2(lutU, 0.5));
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

float smootherstep(float start, float end, float x) {
    float t = clamp((x - start)/(end - start), 0.0, 1.0);
    return t*t*t*(t*(t*6.0 - 15.0) + 10.0);
}

float softCeiling(float lightness, float ceiling, float knee) {
    float below = clamp(0.5 + 0.5*(ceiling - lightness)/knee, 0.0, 1.0);
    return mix(ceiling, lightness, below) - knee*below*(1.0 - below);
}

bool fitsGamut(vec3 linear, float minimumLuminance) {
    return all(greaterThanEqual(linear, vec3(0.0))) && all(lessThanEqual(linear, vec3(1.0)))
        && dot(linear, luminanceWeights) >= minimumLuminance;
}

vec3 oklabGamutFit(vec3 lab, float minimumLuminance) {
    vec3 linear = oklabToLinear(lab);
    if (fitsGamut(linear, minimumLuminance)) return linear;

    float low = 0.0;
    float high = 1.0;
    vec3 fitted = vec3(lab.x*lab.x*lab.x);
    for (int i = 0; i < 8; ++i) {
        float mid = 0.5*(low + high);
        vec3 candidate = oklabToLinear(vec3(lab.x, lab.yz*mid));
        if (fitsGamut(candidate, minimumLuminance)) {
            low = mid;
            fitted = candidate;
        } else {
            high = mid;
        }
    }
    return fitted;
}

vec3 applyContrastEnvelope(float lightness, vec2 chroma) {
    float neutralLightness = pow(contrastLuminance, 1.0/3.0);
    if (lightPalette) {
        float floorLightness = neutralLightness + 0.012;
        float lifted = min(1.0, -softCeiling(-lightness, -floorLightness, 0.055));
        vec3 linear = oklabGamutFit(vec3(lifted, chroma), 0.0);
        float luminance = dot(linear, luminanceWeights);
        if (luminance >= contrastLuminance) return linear;

        float lift = 1.15*(neutralLightness - pow(max(luminance, 0.0001), 1.0/3.0));
        return oklabGamutFit(vec3(min(1.0, lifted + lift), chroma), contrastLuminance);
    }

    float lowered = max(0.0, softCeiling(lightness, neutralLightness - 0.004, 0.045));
    vec3 linear = oklabGamutFit(vec3(lowered, chroma), 0.0);
    float luminance = dot(linear, luminanceWeights);
    return linear * min(1.0, contrastLuminance/max(luminance, 0.00001));
}

void main() {
    // Evaluate canonical ArtworkLeft top-down UVs directly in texture space so
    // native compositing samples (vec2(pixel) + 0.5) / physicalViewport with
    // exact horizontal mirroring across even and odd viewports.
    vec2 uv = gl_FragCoord.xy / fboSize;
    vec2 stage = vec2(uv.x*aspect, uv.y);
    float calm = smootherstep(railBounds.x, railBounds.y, uv.x);
    vec2 warped = stage + flowWarp(stage)*mix(1.0, 0.80, calm);
    vec4 base = paletteGradient(warped);

    const float baseWeight = 0.22;
    vec3 pigment = base.xyz*baseWeight;
    float density = 0.0;
    float overlap = 0.0;
    for (int i = 0; i < poolCount; ++i) {
        vec4 motion = poolMotion[i];
        vec4 pool = poolColorRadius[i];
        vec2 offset = warped - motion.xy;
        float along = dot(offset, motion.zw);
        float across = dot(offset, vec2(-motion.w, motion.z));
        float weight = exp2(-(0.45*along*along + across*across));
        pigment += pool.xyz*weight;
        overlap += density*weight;
        density += weight;
    }
    pigment /= baseWeight + density;

    float glow = overlap/(overlap + 0.6) * live * mix(1.0, 0.65, calm);
    float deviation = 0.75*(pigment.x - base.x) + (lightPalette ? 0.03 : 0.055)*glow;
    float limit = mix(0.115, 0.045, calm) * (lightPalette ? 0.8 : 1.0);
    float lightness = base.x + deviation*limit*inversesqrt(limit*limit + deviation*deviation);
    if (darkPaletteOnly) {
        lightness = softCeiling(lightness, 0.33, 0.04);
    }
    vec2 chroma = mix(pigment.yz, base.yz, 0.18*calm);
    float chromaLimit = max(0.035 + 0.2*lightness, base.w);
    float chromaSq = dot(chroma, chroma);
    if (chromaSq > chromaLimit * chromaLimit) {
        chroma *= chromaLimit * inversesqrt(chromaSq);
    }
    vec3 linear = applyContrastEnvelope(lightness, chroma);
    color = vec4(clamp(linearToSrgb(linear), 0.0, 1.0), 1.0);
}
