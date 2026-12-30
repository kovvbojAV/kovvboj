/*{
    "DESCRIPTION": "Block outline: a flowing mosaic of outlined squares that settles only where the mask is (by default the subject: whatever differs from the frame's corners), with a few stars twinkling in the empty space.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Outline)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "cellSize", "LABEL": "Cell size", "TYPE": "float", "DEFAULT": 26.0, "MIN": 4.0, "MAX": 120.0 },
        { "NAME": "lineWidth", "LABEL": "Line width", "TYPE": "float", "DEFAULT": 1.2, "MIN": 0.3, "MAX": 8.0 },
        { "NAME": "variety", "LABEL": "Block variety", "TYPE": "float", "DEFAULT": 0.55, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "largest", "LABEL": "Largest block", "TYPE": "long", "DEFAULT": 4,
          "VALUES": [ 1, 2, 4 ], "LABELS": [ "1 cell", "2 cells", "4 cells" ] },
        { "NAME": "speed", "LABEL": "Flow speed", "TYPE": "float", "DEFAULT": 1.0, "MIN": 0.0, "MAX": 10.0 },
        { "NAME": "fill", "LABEL": "Fill opacity", "TYPE": "float", "DEFAULT": 0.0, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "stars", "LABEL": "Stars", "TYPE": "float", "DEFAULT": 0.012, "MIN": 0.0, "MAX": 0.2 },

        { "NAME": "colourFrom", "LABEL": "Colour", "TYPE": "long", "DEFAULT": 0,
          "VALUES": [ 0, 1 ], "LABELS": [ "Ink", "Source" ] },
        { "NAME": "ink", "LABEL": "Ink", "TYPE": "color", "DEFAULT": [ 0.855, 0.855, 0.855, 1.0 ] },
        { "NAME": "background", "LABEL": "Background", "TYPE": "color", "DEFAULT": [ 0.0, 0.0, 0.0, 1.0 ] },

        { "NAME": "maskTarget", "LABEL": "Mask", "TYPE": "long", "DEFAULT": 4,
          "VALUES": [ 0, 1, 2, 3, 4, 5, 6, 7 ],
          "LABELS": [ "Whole picture", "Shadows", "Midtones", "Highlights", "Subject", "Colourful areas", "Edges", "Input alpha" ] },
        { "NAME": "maskThreshold", "LABEL": "Mask threshold", "TYPE": "float", "DEFAULT": 0.12, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "maskSoftness", "LABEL": "Mask softness", "TYPE": "float", "DEFAULT": 0.02, "MIN": 0.0, "MAX": 0.5 },
        { "NAME": "maskInvert", "LABEL": "Invert mask", "TYPE": "bool", "DEFAULT": false }
    ],
    "PHASE_INPUTS": [ { "PARAM": "speed", "INDEX": 0 } ]
}*/

// Sizes are pixels at 1080p and scale with the output.
//
// Blocks come from a quadtree over the cell grid: a 4x4 or 2x2 block holds
// together when its dice roll says so and the mask covers it; otherwise it
// splits (a 2x2 can also split into two 2x1 bars). Each block re-rolls at its
// own moment as the flow phase advances, so the mosaic churns rather than
// strobing all at once.

uniform float PHASE_TIME_0;

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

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

// --- Mask (same block in Riso.fs) ------------------------------------------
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

// Mask at the centre of grid cell `g` (in cells).
bool cellIn(vec2 g, float cell) {
    return maskAt(clamp((g + 0.5) * cell / RENDERSIZE, 0.0, 1.0)) > 0.5;
}

// The block's dice for this moment: each block re-rolls when the shared flow
// phase passes its own random offset.
vec3 roll(vec2 b, uint level) {
    float t = PHASE_TIME_0 * 0.5 + hash3(b, level + 40u).x;
    return hash3(b + floor(t) * 97.0, level);
}

void main() {
    vec2 px = isf_FragNormCoord * RENDERSIZE;
    float k1080 = RENDERSIZE.y / 1080.0;
    float cell = cellSize * k1080;
    vec2 g = floor(px / cell);

    // Find the block this pixel belongs to: origin and size, in cells.
    vec2 origin = g, size = vec2(1.0);
    bool found = false;
    if (largest >= 4) {
        vec2 b = floor(g / 4.0);
        if (roll(b, 2u).x < variety * 0.35
            && cellIn(b * 4.0, cell) && cellIn(b * 4.0 + vec2(3, 0), cell)
            && cellIn(b * 4.0 + vec2(0, 3), cell) && cellIn(b * 4.0 + 3.0, cell)
            && cellIn(b * 4.0 + 1.5, cell)) {
            origin = b * 4.0; size = vec2(4.0); found = true;
        }
    }
    if (!found && largest >= 2) {
        vec2 b = floor(g / 2.0);
        vec3 r = roll(b, 1u);
        if (r.x < variety * 0.7) {
            // A whole 2x2, or one of its two halves along a random axis.
            bool whole = r.y < 0.5;
            vec2 axis = r.z < 0.5 ? vec2(1, 0) : vec2(0, 1);
            vec2 o = whole ? b * 2.0 : b * 2.0 + axis.yx * (g - b * 2.0);
            vec2 sz = whole ? vec2(2.0) : vec2(1.0) + axis;
            if (cellIn(o, cell) && cellIn(o + sz - 1.0, cell)) {
                origin = o; size = sz; found = true;
            }
        }
    }
    bool inside = found || cellIn(g, cell);

    vec3 col = background.rgb;
    if (inside) {
        vec2 local = px - origin * cell;
        vec2 ext = size * cell;
        float d = min(min(local.x, local.y), min(ext.x - local.x, ext.y - local.y));
        float w = lineWidth * k1080;
        float line = 1.0 - smoothstep(w - 0.5, w + 0.5, d);
        vec3 c = colourFrom == 1
            ? IMG_NORM_PIXEL(inputImage, clamp((origin + size * 0.5) * cell / RENDERSIZE, 0.0, 1.0)).rgb
            : ink.rgb;
        col = mix(col, c, max(line, fill));
    } else if (stars > 0.0) {
        // Stars: a sparse scatter of soft dots that twinkle out of step.
        float sc = 6.0 * k1080;
        vec2 sg = floor(px / sc);
        vec3 h = hash3(sg, 9u);
        if (h.x < stars) {
            vec2 c = (sg + 0.2 + 0.6 * h.yz) * sc;
            float tw = 0.6 + 0.4 * sin(PHASE_TIME_0 * 3.0 + h.y * 40.0);
            float a = 1.0 - smoothstep(0.5 * k1080, 1.5 * k1080, distance(px, c));
            col = mix(col, ink.rgb, 0.6 * tw * a);
        }
    }
    gl_FragColor = vec4(col, 1.0);
}
