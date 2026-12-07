uniform isampler2D noise;

ivec2 fragPixel() {
    ivec2 pixel = ivec2(gl_FragCoord.xy);
    pixel.y = int(physicalViewport.y) - 1 - pixel.y;
    return pixel;
}

vec3 ignDither(ivec2 pixel) {
    vec2 p = vec2(uvec2(pixel) & uvec2(127u));
    float d1 = fract(dot(p, vec2(0.06711056, 0.00583715)));
    float d2 = fract(dot(p, vec2(0.00583715, 0.06711056)) + 0.4173291);
    const vec3 m = vec3(52.9829189, 39.20495, 93.06832);
    return (fract(d1 * m) - fract(d2 * m)) * (1.0 / 255.0);
}
vec3 samplePigment(sampler2D tex, ivec2 basePixel, bool mirrored) {
    ivec2 pixel = basePixel;
    if (mirrored) pixel.x = int(physicalViewport.x) - 1 - pixel.x;
    vec2 uv = (vec2(pixel) + 0.5) / physicalViewport;
    return clamp(texture(tex, uv).rgb + ignDither(pixel), 0.0, 1.0);
}

vec3 sampleGradient(ivec2 basePixel, uvec3 steps, vec4 quiet, isampler2D lookup) {
    uvec2 pixel = uvec2(basePixel);
    uint index = (steps.x + pixel.x*steps.y + pixel.y*steps.z) >> 16;
    if (index <= 13762u && quiet.a == 1.0) return quiet.rgb;
    ivec4 entry = texelFetch(lookup, ivec2(index & 255u, index >> 8), 0);
    ivec3 value = entry.rgb;
    if (entry.a != 0) value += texelFetch(noise, ivec2(pixel & uvec2(127u)), 0).rgb;
    // Clamp before shifting so negative channels round to zero.
    ivec3 rounded = (max(value, ivec3(0)) + 8192) >> 14;
    return vec3(min(rounded, ivec3(255))) / 255.0;
}
