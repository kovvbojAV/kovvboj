/*{
    "DESCRIPTION": "Riso: a two-ink risograph print. The picture is separated into two inks, each screened as halftone dots at its own angle (or stippled), printed slightly out of register onto textured paper.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Riso)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize", "Halftone" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "dotSize", "LABEL": "Dot size", "TYPE": "float", "DEFAULT": 5.0, "MIN": 1.0, "MAX": 32.0 },
        { "NAME": "screen", "LABEL": "Screen", "TYPE": "long", "DEFAULT": 0,
          "VALUES": [ 0, 1 ], "LABELS": [ "Halftone", "Stipple" ] },
        { "NAME": "separation", "LABEL": "Separation", "TYPE": "long", "DEFAULT": 0,
          "VALUES": [ 0, 1 ], "LABELS": [ "Chroma", "Natural" ] },

        { "NAME": "ink1", "LABEL": "Ink 1", "TYPE": "color", "DEFAULT": [ 1.0, 0.271, 0.227, 1.0 ] },
        { "NAME": "ink2", "LABEL": "Ink 2", "TYPE": "color", "DEFAULT": [ 0.114, 0.306, 0.847, 1.0 ] },
        { "NAME": "paper", "LABEL": "Paper", "TYPE": "color", "DEFAULT": [ 0.957, 0.941, 0.902, 1.0 ] },

        { "NAME": "drift", "LABEL": "Plate 2 drift", "TYPE": "point2D", "DEFAULT": [ 2.0, 3.0 ], "MIN": [ -40.0, -40.0 ], "MAX": [ 40.0, 40.0 ] },
        { "NAME": "bleed", "LABEL": "Ink bleed", "TYPE": "float", "DEFAULT": 0.4, "MIN": 0.0, "MAX": 2.0 },
        { "NAME": "fibre", "LABEL": "Paper fibre", "TYPE": "float", "DEFAULT": 0.6, "MIN": 0.0, "MAX": 2.0 },

        { "NAME": "maskTarget", "LABEL": "Mask", "TYPE": "long", "DEFAULT": 0,
          "VALUES": [ 0, 1, 2, 3, 4, 5, 6, 7 ],
          "LABELS": [ "Whole picture", "Shadows", "Midtones", "Highlights", "Subject", "Colourful areas", "Edges", "Input alpha" ] },
        { "NAME": "maskThreshold", "LABEL": "Mask threshold", "TYPE": "float", "DEFAULT": 0.15, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "maskSoftness", "LABEL": "Mask softness", "TYPE": "float", "DEFAULT": 0.02, "MIN": 0.0, "MAX": 0.5 },
        { "NAME": "maskInvert", "LABEL": "Invert mask", "TYPE": "bool", "DEFAULT": false }
    ]
}*/

// Sizes are pixels at 1080p and scale with the output, so the print holds
// from 720p to 4K.
//
// Separation: each ink filters the paper (a multiplicative transmittance).
// In log space a print is paper + c1*log(ink1) + c2*log(ink2), so the two
// coverages are a 2x2 least-squares fit of the source against the inks. That
// works for any pair of inks, not just red and blue.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
const float ANGLE1 = 0.2618;  // 15 degrees
const float ANGLE2 = 1.3090;  // 75 degrees
const float MAX_DOT = 0.85;

// PCG3D, Jarzynski & Olano, JCGT 2020. Integer-only, so it stays stable as
// coordinates grow.
uvec3 pcg3d(uvec3 v) {
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> 16u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return v;
}
vec3 hash3(vec2 p, uint seed) {
    return vec3(pcg3d(uvec3(ivec2(floor(p)), seed)) >> 8u) / 16777216.0;
}
float valueNoise(vec2 p, uint seed) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash3(i, seed).x, hash3(i + vec2(1, 0), seed).x, f.x),
               mix(hash3(i + vec2(0, 1), seed).x, hash3(i + vec2(1, 1), seed).x, f.x), f.y);
}

// --- Mask (same block in Block outline.fs) ---------------------------------
float targetMatch(vec2 uv) {
    vec4 c = IMG_NORM_PIXEL(inputImage, uv);
    float y = dot(c.rgb, LUMA);
    if (maskTarget == 1) return 1.0 - y;
    if (maskTarget == 2) return 1.0 - abs(y - 0.5) * 2.0;
    if (maskTarget == 3) return y;
    if (maskTarget == 4) {
        // "Subject" is whatever differs from every corner of the frame.
        // ponytail: one texel per corner; noisy footage may want a small
        // average per corner, or a 1x1 pass that does it once per frame.
        float d = 1e3;
        for (int i = 0; i < 4; i++) {
            vec2 k = vec2(float(i & 1), float(i >> 1)) * 0.96 + 0.02;
            d = min(d, distance(c.rgb, IMG_NORM_PIXEL(inputImage, k).rgb));
        }
        return d;
    }
    if (maskTarget == 5) return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
    if (maskTarget == 6) {
        vec2 o = 1.5 / RENDERSIZE;
        float l = dot(IMG_NORM_PIXEL(inputImage, uv - vec2(o.x, 0.0)).rgb, LUMA);
        float r = dot(IMG_NORM_PIXEL(inputImage, uv + vec2(o.x, 0.0)).rgb, LUMA);
        float d = dot(IMG_NORM_PIXEL(inputImage, uv - vec2(0.0, o.y)).rgb, LUMA);
        float u = dot(IMG_NORM_PIXEL(inputImage, uv + vec2(0.0, o.y)).rgb, LUMA);
        return length(vec2(r - l, u - d)) * 2.0;
    }
    if (maskTarget == 7) return c.a;
    return 1.0;
}
float maskAt(vec2 uv) {
    if (maskTarget == 0) return 1.0;
    float m = smoothstep(maskThreshold - maskSoftness, maskThreshold + maskSoftness + 1e-4, targetMatch(uv));
    return maskInvert ? 1.0 - m : m;
}
// ---------------------------------------------------------------------------

// Ink coverages (0..1) for `src`.
vec2 separate(vec3 src) {
    if (separation == 0) {
        // Chroma: a colour leaning towards one ink prints in that ink alone;
        // darkness prints in both, overprinting towards black the way a riso
        // printer builds shadows from two drums.
        float y = dot(src, LUMA);
        // How far the colour leans along the ink1 <-> ink2 hue axis. Past a
        // small dead zone a colour prints in the ink it leans to, so a pale
        // cream goes to the warm ink while a muted skin tone doesn't.
        vec3 i1 = ink1.rgb - dot(ink1.rgb, LUMA), i2 = ink2.rgb - dot(ink2.rgb, LUMA);
        float lean = dot(src - y, (i1 - i2) / max(length(i1 - i2), 1e-4));
        float r = smoothstep(0.1, 0.17, lean), b = smoothstep(0.1, 0.17, -lean);
        // Ink 2 is the key plate, ink 1 joins it in the shadows. Tone is read
        // in linear light, which is what puts the punch in the midtones.
        float lin = pow(y, 2.2);
        float key = smoothstep(0.85, 0.08, lin);
        float shadow = smoothstep(0.45, 0.02, lin);
        return vec2(max(r, shadow * (1.0 - b)), max(b, key) * (1.0 - r));
    }
    // Natural: the coverages that best reproduce `src` on this paper.
    vec3 a = log(max(ink1.rgb / paper.rgb, 0.02));
    vec3 b = log(max(ink2.rgb / paper.rgb, 0.02));
    vec3 y = log(clamp(src / paper.rgb, 0.02, 1.0));
    float aa = dot(a, a), bb = dot(b, b), ab = dot(a, b);
    float ay = dot(a, y), by = dot(b, y);
    float det = aa * bb - ab * ab;
    vec2 c = det > 1e-6 ? vec2(bb * ay - ab * by, aa * by - ab * ay) / det : vec2(ay / aa, 0.0);
    // Keep the fit inside "no ink is negative": drop the losing ink and refit.
    if (c.x < 0.0) c = vec2(0.0, by / bb);
    else if (c.y < 0.0) c = vec2(ay / aa, 0.0);
    return clamp(c, 0.0, 1.0);
}

mat2 rot(float a) { return mat2(cos(a), sin(a), -sin(a), cos(a)); }

// One plate's ink (0..1) at pixel `px`: a rotated cosine-spot screen whose
// coverage is read once per screen cell, so every dot is a clean shape.
float plate(vec2 px, float angle, int which, float soft) {
    float s = dotSize * RENDERSIZE.y / 1080.0;
    if (screen == 1) {
        // Stipple: per-pixel random threshold, dot size ignored.
        float grain = max(1.0, 1.5 * RENDERSIZE.y / 1080.0);
        float c = separate(IMG_NORM_PIXEL(inputImage, px / RENDERSIZE).rgb)[which];
        float r = hash3(px / grain, uint(which) + 7u).x;
        return smoothstep(-0.15 * soft, 0.15 * soft + 1e-3, c - r);
    }
    vec2 p = rot(angle) * px / s;
    vec2 centre = transpose(rot(angle)) * ((floor(p) + 0.5) * s);
    // ponytail: the largest dot stops at MAX_DOT so paper always shows between
    // dots, as on a riso drum; a solid-fill control could lift it if wanted.
    float c = MAX_DOT * separate(IMG_NORM_PIXEL(inputImage, centre / RENDERSIZE).rgb)[which];
    float t = 0.5 + 0.25 * (cos(6.2831853 * p.x) + cos(6.2831853 * p.y));
    float w = fwidth(t) * soft;
    return smoothstep(-w, w, t - (1.0 - c));
}

void main() {
    vec2 uv = isf_FragNormCoord;
    vec2 px = uv * RENDERSIZE;
    vec4 src = IMG_NORM_PIXEL(inputImage, uv);
    float k = RENDERSIZE.y / 1080.0;

    float soft = 0.5 + bleed * 1.5;
    float c1 = plate(px, ANGLE1, 0, soft);
    float c2 = plate(px - drift * k, ANGLE2, 1, soft);

    // Paper: fine grain, long fibres, faint stains, soft vignette.
    vec2 q = px / k;
    float grain = hash3(q, 3u).x - 0.5;
    float fibres = valueNoise(vec2(q.x * 0.02, q.y * 0.35), 11u) - 0.5;
    float stains = valueNoise(q * 0.004, 5u) - 0.5;
    vec2 v = uv - 0.5;
    float tex = 1.0 + fibre * (0.035 * grain + 0.05 * fibres + 0.06 * stains - 0.25 * dot(v, v));

    vec3 t1 = mix(vec3(1.0), ink1.rgb / max(paper.rgb, 1e-3), c1);
    vec3 t2 = mix(vec3(1.0), ink2.rgb / max(paper.rgb, 1e-3), c2);
    vec3 print = clamp(paper.rgb * t1 * t2 * tex, 0.0, 1.0);

    float m = maskAt(uv);
    gl_FragColor = vec4(mix(src.rgb, print, m), mix(src.a, 1.0, m));
}
