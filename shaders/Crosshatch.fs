/*{
    "DESCRIPTION": "Crosshatch: the picture drawn in short hatched strokes. Each extra layer crosses at a new angle and only reaches further into the bright tones; strokes break and wobble like a hand-drawn engraving.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Crosshatch)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "spacing", "LABEL": "Line spacing", "TYPE": "float", "DEFAULT": 9.0, "MIN": 2.0, "MAX": 60.0 },
        { "NAME": "lineWidth", "LABEL": "Line width", "TYPE": "float", "DEFAULT": 2.5, "MIN": 0.3, "MAX": 12.0 },
        { "NAME": "layers", "LABEL": "Layers", "TYPE": "long", "DEFAULT": 5,
          "VALUES": [ 1, 2, 3, 4, 5 ], "LABELS": [ "1", "2", "3", "4", "5" ] },
        { "NAME": "angle", "LABEL": "Angle", "TYPE": "float", "DEFAULT": 45.0, "MIN": 0.0, "MAX": 360.0 },
        { "NAME": "dropout", "LABEL": "Stroke dropout", "TYPE": "float", "DEFAULT": 0.08, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "jitter", "LABEL": "Wobble", "TYPE": "float", "DEFAULT": 0.25, "MIN": 0.0, "MAX": 1.0 },

        { "NAME": "ink", "LABEL": "Ink", "TYPE": "color", "DEFAULT": [ 0.92, 0.91, 0.88, 1.0 ] },
        { "NAME": "paper", "LABEL": "Paper", "TYPE": "color", "DEFAULT": [ 0.04, 0.04, 0.04, 1.0 ] },
        { "NAME": "invert", "LABEL": "Invert tones", "TYPE": "bool", "DEFAULT": false }
    ]
}*/

// Sizes are pixels at 1080p and scale with the output.
//
// Strokes are drawn as dashes. Each dash reads the picture once, at its own
// centre, and is drawn whole or not at all, so tone boundaries break the hatch
// into strokes instead of slicing lines mid-dash. Ink is light by default, so a
// stroke means light: bright tones collect more layers.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
const float FLOOR = 0.3;  // darkest tone that gets a stroke
const float FULL = 0.75;  // tone that gets every layer
const float DASH = 3.5;  // dash length, in line spacings
// Each layer's angle from the base Angle (degrees) and sideways shift (in
// spacings): the first two cross in a steep zigzag, the next two lay the same
// directions again between the first lines, the last runs down the middle.
const float OFFSETS[5] = float[5](20.0, 70.0, 20.0, 70.0, 45.0);
const float SHIFTS[5] = float[5](0.0, 0.0, 0.5, 0.5, 0.25);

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

float tone(vec2 px) {
    float y = dot(IMG_NORM_PIXEL(inputImage, clamp(px / RENDERSIZE, 0.0, 1.0)).rgb, LUMA);
    // A little contrast, so shadows go clean black and highlights fill in.
    y = clamp((y - 0.5) * 1.2 + 0.5, 0.0, 1.0);
    return invert ? 1.0 - y : y;
}

// Coverage (0..1) of one hatch layer at `px`.
float layer(vec2 px, int k, float k1080) {
    float s = spacing * k1080;
    float a = radians(angle + OFFSETS[k]);
    vec2 dir = vec2(cos(a), sin(a));
    vec2 nrm = vec2(-dir.y, dir.x);
    vec2 q = vec2(dot(px, dir), dot(px, nrm)) / s - vec2(0.0, SHIFTS[k]);  // along, across

    float line = floor(q.y + 0.5);
    // Stagger dashes from line to line so the gaps don't stack up.
    float along = q.x + hash3(vec2(line, 0.0), uint(k) * 31u + 1u).x * DASH;
    float seg = floor(along / DASH);
    vec3 h = hash3(vec2(line, seg), uint(k) * 31u + 2u);
    if (h.x < dropout) return 0.0;

    // Read the picture at the dash's centre. Nothing draws below FLOOR, and
    // each extra layer needs a brighter tone than the one before.
    float mid = (seg + 0.5) * DASH - (along - q.x);
    vec2 centre = (dir * mid + nrm * (line + SHIFTS[k])) * s;
    if (tone(centre) < FLOOR + (FULL - FLOOR) * float(k) / float(layers)) return 0.0;

    // Dash with a random trim at each end and a sideways wobble.
    float u = along - seg * DASH;
    float trim = 0.15 + 0.35 * h.y;
    float off = (h.z - 0.5) * jitter * 0.6;
    float halfW = 0.5 * lineWidth * k1080 / s;
    float dy = abs(q.y - line - off);
    float aa = fwidth(q.y);
    float body = smoothstep(halfW + aa, halfW - aa, dy);
    float ends = smoothstep(trim - aa, trim + aa, u) * smoothstep(DASH - trim * 0.6 + aa, DASH - trim * 0.6 - aa, u);
    return body * ends;
}

void main() {
    vec2 px = isf_FragNormCoord * RENDERSIZE;
    float k1080 = RENDERSIZE.y / 1080.0;
    float cover = 0.0;
    for (int k = 0; k < 5; k++) {
        if (k >= layers) break;
        cover = max(cover, layer(px, k, k1080));
    }
    gl_FragColor = vec4(mix(paper.rgb, ink.rgb, cover), 1.0);
}
